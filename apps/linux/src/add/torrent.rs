//! A torrent in the dialog, with its files to choose from.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::protocol::{InspectParams, InspectTorrent};
use ldm_ipc::types::{AddRequest, TorrentPreview};

use crate::engine::Engine;
use crate::files::FileTree;
use crate::links;

/// A message to the engine must not be longer than 16 MiB, and Base64 makes it a third larger.
const LARGEST_FILE: usize = 11 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A magnet link, or the address of a torrent file.
    Link(String),
    /// Content in Base64.
    File(String),
}

pub struct Torrent {
    pub root: adw::ExpanderRow,
    pub source: Source,
    files: FileTree,
    remove: gtk::Button,
    spinner: adw::Spinner,
    preview: RefCell<Option<TorrentPreview>>,
    search: RefCell<Option<glib::JoinHandle<()>>>,
}

impl Drop for Torrent {
    fn drop(&mut self) {
        if let Some(search) = self.search.take() {
            search.abort();
        }
    }
}

impl Torrent {
    /// `changed` hears about new files and choices, `removed` about the button.
    pub fn new(
        source: Source,
        name: &str,
        changed: impl Fn() + Clone + 'static,
        removed: impl Fn(&Source) + 'static,
    ) -> Rc<Self> {
        let files = FileTree::new(false);
        let spinner = adw::Spinner::builder().valign(gtk::Align::Center).build();
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Remove")
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .build();
        let root = adw::ExpanderRow::builder()
            .title(name)
            .subtitle("Looking for the files…")
            .use_markup(false)
            .title_lines(2)
            .enable_expansion(false)
            .build();
        root.add_suffix(&spinner);
        root.add_suffix(&remove);
        root.add_row(&files);
        // A magnet link goes away with its line.
        remove.set_visible(matches!(source, Source::File(_)));

        let torrent = Rc::new(Self {
            root,
            source,
            files,
            remove,
            spinner,
            preview: RefCell::default(),
            search: RefCell::default(),
        });
        torrent.files.connect_chosen(glib::clone!(
            #[weak]
            torrent,
            #[strong]
            changed,
            move |_| {
                torrent.describe();
                changed();
            }
        ));
        torrent.remove.connect_clicked(glib::clone!(
            #[weak]
            torrent,
            move |_| removed(&torrent.source)
        ));
        torrent
    }

    /// Finds out which files there are. Ends with the torrent.
    pub fn look(self: &Rc<Self>, engine: &Rc<Engine>, done: impl Fn() + 'static) {
        let (engine, torrent) = (engine.clone(), Rc::downgrade(self));
        let question = match self.source.clone() {
            Source::Link(url) => InspectParams { url: Some(url), torrent: None },
            Source::File(torrent) => InspectParams { url: None, torrent: Some(torrent) },
        };
        let search = glib::spawn_future_local(async move {
            let answer = engine.search::<InspectTorrent>(question).await;
            let Some(torrent) = torrent.upgrade() else { return };
            // Otherwise it would end itself.
            torrent.search.take();
            torrent.spinner.set_visible(false);
            match answer {
                Ok(preview) => torrent.show(preview),
                // The engine may still manage to add it.
                Err(problem) => torrent.root.set_subtitle(&problem.message),
            }
            done();
        });
        self.search.replace(Some(search));
    }

    fn show(&self, preview: TorrentPreview) {
        if !preview.name.is_empty() {
            self.root.set_title(&preview.name);
        }
        self.files.reset(&preview.files);
        let several = preview.files.len() > 1;
        self.root.set_enable_expansion(several);
        self.root.set_expanded(several);
        self.preview.replace(Some(preview));
        self.describe();
    }

    fn describe(&self) {
        let summary = match self.files.chosen().is_empty() {
            true => "Choose at least one file".into(),
            false => self.files.summary(),
        };
        self.root.set_subtitle(&summary);
    }

    pub fn name(&self) -> String {
        self.root.title().into()
    }

    /// Not while its files are unknown.
    pub fn has_nothing_chosen(&self) -> bool {
        self.preview.borrow().is_some() && self.files.chosen().is_empty()
    }

    pub fn size(&self) -> u64 {
        if self.preview.borrow().is_some() { self.files.chosen_size() } else { 0 }
    }

    pub fn request(&self) -> AddRequest {
        let mut request = match &self.source {
            Source::Link(link) => AddRequest::new(link.as_str()),
            Source::File(content) => AddRequest { torrent: Some(content.clone()), ..AddRequest::default() },
        };
        let chosen = self.files.chosen();
        let all = self.preview.borrow().as_ref().map_or(0, |preview| preview.files.len());
        request.files = (chosen.len() < all).then_some(chosen);
        request
    }
}

/// The name to show until the engine has looked into it.
pub fn title_of(link: &str) -> String {
    if !links::is_magnet(link) {
        let path = link.split(['?', '#']).next().unwrap_or_default();
        let name = path.rsplit('/').next().unwrap_or_default();
        return glib::Uri::unescape_string(name, None).map(Into::into).unwrap_or_else(|| name.to_owned());
    }
    links::magnet_name(link).unwrap_or_else(|| "Magnet link".into())
}

pub async fn read(file: &gio::File) -> Result<Source, String> {
    let name = file.basename().unwrap_or_default().display().to_string();
    let (content, _) = file
        .load_bytes_future()
        .await
        .map_err(|error| format!("Cannot read “{name}”: {}", error.message()))?;
    if content.len() > LARGEST_FILE {
        return Err(format!("“{name}” is too large for a torrent file"));
    }
    // Every torrent file is a dictionary in this encoding.
    if !content.starts_with(b"d") {
        return Err(format!("“{name}” is not a torrent file"));
    }
    Ok(Source::File(glib::base64_encode(&content).into()))
}
