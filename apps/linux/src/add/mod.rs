//! Adding links, magnet links and torrent files, with a choice of files and all options.

mod form;
mod submit;
mod torrent;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use ldm_ipc::types::{Settings, format};

use crate::engine::Engine;
use crate::links::{Offer, is_magnet};
use crate::space::shortage;
use crate::speed::SpeedLimit;
use crate::widgets::is_enter;
use crate::window::Window;
use crate::{checksum, folder, links};
use submit::read_mirrors;
use torrent::{Source, Torrent};

const WIDTH: i32 = 520;
/// A magnet link is only looked into once it is no longer being typed.
const TYPING_PAUSE: Duration = Duration::from_millis(600);

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct AddDialog {
        pub engine: OnceCell<Rc<Engine>>,
        pub window: glib::WeakRef<Window>,
        pub default_connections: Cell<u32>,
        pub default_folder: RefCell<PathBuf>,
        /// `None` leaves the choice to the engine's settings.
        pub folder: RefCell<Option<PathBuf>>,
        pub busy: Cell<bool>,
        pub closed: Cell<bool>,
        pub torrents: RefCell<Vec<Rc<Torrent>>>,
        pub typing: RefCell<Option<glib::SourceId>>,

        pub links: gtk::TextView,
        /// Keeps hyphens out of wrapped links.
        pub plain_wrapping: OnceCell<gtk::TextTag>,
        pub error: gtk::Label,
        pub torrents_group: adw::PreferencesGroup,
        pub name: adw::EntryRow,
        pub folder_row: OnceCell<adw::ActionRow>,
        pub space: gtk::Label,
        pub priority: adw::ComboRow,
        pub options: adw::ExpanderRow,
        pub connections: OnceCell<adw::SpinRow>,
        pub speed: OnceCell<SpeedLimit>,
        pub checksum: adw::EntryRow,
        pub mirrors: adw::EntryRow,
        pub paused: adw::SwitchRow,
        pub form: gtk::Box,
        pub add_button: gtk::Button,
        pub add_label: gtk::Stack,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AddDialog {
        const NAME: &'static str = "LdmAddDialog";
        type Type = super::AddDialog;
        type ParentType = adw::Dialog;
    }

    impl ObjectImpl for AddDialog {}
    impl WidgetImpl for AddDialog {}
    impl AdwDialogImpl for AddDialog {
        fn closed(&self) {
            self.closed.set(true);
        }
    }
}

glib::wrapper! {
    pub struct AddDialog(ObjectSubclass<imp::AddDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl AddDialog {
    pub fn new(window: &Window, engine: &Rc<Engine>, settings: &Settings, offer: Offer) -> Self {
        let dialog: Self = glib::Object::builder()
            .property("title", "Add Download")
            .property("follows-content-size", true)
            .build();
        let imp = dialog.imp();
        let _ = imp.engine.set(engine.clone());
        imp.window.set(Some(window));
        imp.default_connections.set(settings.connections);
        imp.default_folder.replace(settings.download_dir.clone());
        dialog.build(settings);
        if offer.is_empty() {
            dialog.prefill_from_clipboard();
        } else {
            dialog.add(offer);
        }
        dialog
    }

    fn text(&self) -> String {
        let buffer = self.imp().links.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).into()
    }

    /// Appends to what is already there.
    pub fn add(&self, offer: Offer) {
        if !offer.links.is_empty() {
            let mut lines = links::lines(&self.text());
            for link in offer.links {
                if !lines.contains(&link) {
                    lines.push(link);
                }
            }
            self.imp().links.buffer().set_text(&lines.join("\n"));
            self.look_into_magnets();
        }
        for file in offer.torrents {
            self.add_torrent_file(file);
        }
    }

    fn prefill_from_clipboard(&self) {
        let clipboard = self.clipboard();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            async move {
                let Ok(Some(text)) = clipboard.read_text_future().await else { return };
                let Some(links) = links::only_links(&text) else { return };
                if dialog.text().is_empty() && dialog.imp().torrents.borrow().is_empty() {
                    dialog.add(links.into());
                    // Typing replaces the suggestion.
                    let buffer = dialog.imp().links.buffer();
                    buffer.select_range(&buffer.start_iter(), &buffer.end_iter());
                }
            }
        ));
    }

    // Torrents

    fn pick_torrents(&self) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            async move {
                if let Some(offer) = links::pick_torrents(&dialog).await {
                    dialog.add(offer);
                }
            }
        ));
    }

    fn add_torrent_file(&self, file: gio::File) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            async move {
                match torrent::read(&file).await {
                    Ok(source) => {
                        let name = file.basename().unwrap_or_default();
                        dialog.show_torrent(source, &name.with_extension("").to_string_lossy());
                    }
                    Err(message) => dialog.show_error(&message),
                }
            }
        ));
    }

    /// Shows the files of new magnet links and forgets those that are gone from the text.
    fn look_into_magnets(&self) {
        if let Some(timer) = self.imp().typing.take() {
            timer.remove();
        }
        let magnets: Vec<String> =
            links::lines(&self.text()).into_iter().filter(|line| is_magnet(line)).collect();
        let known: Vec<Source> =
            self.imp().torrents.borrow().iter().map(|torrent| torrent.source.clone()).collect();
        for source in known {
            if matches!(&source, Source::Magnet(link) if !magnets.contains(link)) {
                self.forget_torrent(&source);
            }
        }
        for link in magnets {
            let title = torrent::magnet_title(&link);
            self.show_torrent(Source::Magnet(link), &title);
        }
    }

    fn show_torrent(&self, source: Source, name: &str) {
        let imp = self.imp();
        if imp.torrents.borrow().iter().any(|torrent| torrent.source == source) {
            return;
        }
        let torrent = Torrent::new(
            source,
            name,
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move || dialog.refresh()
            ),
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |source: &Source| dialog.forget_torrent(source)
            ),
        );
        imp.torrents_group.add(&torrent.root);
        imp.torrents.borrow_mut().push(torrent.clone());
        self.refresh();
        let engine = imp.engine.get().unwrap().clone();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            async move {
                torrent.inspect(engine).await;
                dialog.refresh();
            }
        ));
    }

    fn forget_torrent(&self, source: &Source) {
        let imp = self.imp();
        let position = imp.torrents.borrow().iter().position(|torrent| torrent.source == *source);
        if let Some(position) = position {
            let torrent = imp.torrents.borrow_mut().remove(position);
            imp.torrents_group.remove(&torrent.root);
        }
        self.refresh();
    }

    // Input

    fn links_changed(&self) {
        let imp = self.imp();
        let buffer = imp.links.buffer();
        buffer.apply_tag(imp.plain_wrapping.get().unwrap(), &buffer.start_iter(), &buffer.end_iter());
        imp.error.set_visible(false);
        self.refresh();
        if let Some(timer) = imp.typing.take() {
            timer.remove();
        }
        let timer = glib::timeout_add_local_once(
            TYPING_PAUSE,
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move || {
                    dialog.imp().typing.take();
                    dialog.look_into_magnets();
                }
            ),
        );
        imp.typing.replace(Some(timer));
    }

    /// The link if there is only one, and no torrent.
    fn single_link(&self) -> Option<String> {
        let mut lines = links::lines(&self.text());
        let is_single = lines.len() <= 1 && self.imp().torrents.borrow().is_empty();
        is_single.then(|| lines.pop().unwrap_or_default()).filter(|link| !is_magnet(link))
    }

    /// Shows only what fits what is going to be added.
    fn refresh(&self) {
        let imp = self.imp();
        let torrents = imp.torrents.borrow();
        let count = links::lines(&self.text()).len()
            + torrents.iter().filter(|torrent| matches!(torrent.source, Source::File(_))).count();
        let is_undecided = torrents.iter().any(|torrent| torrent.has_nothing_chosen());
        imp.add_button.set_sensitive(count > 0 && !is_undecided && !imp.busy.get());
        imp.torrents_group.set_visible(!torrents.is_empty());
        imp.torrents_group.set_title(if torrents.len() == 1 {
            "Files in the Torrent"
        } else {
            "Files in the Torrents"
        });
        // One name, checksum or list of mirrors cannot fit several files.
        let is_single = self.single_link().is_some();
        for row in [&imp.name, &imp.checksum, &imp.mirrors] {
            row.set_visible(is_single);
        }
        // Peers decide how many connections there are.
        let only_torrents = !torrents.is_empty() && count == torrents.len();
        imp.connections.get().unwrap().set_visible(!only_torrents);
        self.check_space(torrents.iter().map(|torrent| torrent.size()).sum());
    }

    fn check_space(&self, needed: u64) {
        let imp = self.imp();
        if needed == 0 {
            return imp.space.set_visible(false);
        }
        let folder = imp.folder.borrow().clone().unwrap_or_else(|| imp.default_folder.borrow().clone());
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            async move {
                let shortage = shortage(BTreeMap::from([(folder, needed)])).await;
                let label = &dialog.imp().space;
                label.set_visible(shortage.is_some());
                if let Some(shortage) = shortage {
                    label.set_text(&format!(
                        "This needs {} more than there is on the drive of the folder",
                        format::size(shortage.missing)
                    ));
                }
            }
        ));
    }

    fn checksum_changed(&self) {
        let row = &self.imp().checksum;
        let (title, class) = match checksum::read(&row.text()) {
            Ok(None) => (CHECKSUM.to_owned(), None),
            Ok(Some(checksum)) => (format!("Checksum: {}", checksum.kind), Some("success")),
            Err(problem) => (format!("Checksum: {problem}"), Some("error")),
        };
        describe(row, &title, class);
    }

    fn mirrors_changed(&self) {
        let row = &self.imp().mirrors;
        let (title, class) = match read_mirrors(&row.text()) {
            Ok(mirrors) => match mirrors.len() {
                0 => (MIRRORS.to_owned(), None),
                1 => ("Mirrors: 1. Add more after a space".into(), None),
                count => (format!("Mirrors: {count}"), None),
            },
            Err(_) => ("Mirrors: only web links are possible".into(), Some("error")),
        };
        describe(row, &title, class);
    }

    /// Enter submits a single link, but starts a new line once there are several.
    fn key_pressed(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let submits = modifiers.contains(gdk::ModifierType::CONTROL_MASK)
            || (!modifiers.contains(gdk::ModifierType::SHIFT_MASK)
                && self.imp().links.buffer().line_count() == 1);
        if !is_enter(key) || !submits {
            return glib::Propagation::Proceed;
        }
        self.submit();
        glib::Propagation::Stop
    }

    fn folder_picked(&self, folder: Result<PathBuf, &str>) {
        match folder {
            Ok(folder) => {
                self.imp().folder_row.get().unwrap().set_subtitle(&folder::display(&folder));
                self.imp().folder.replace(Some(folder));
                self.refresh();
            }
            Err(message) => self.show_error(message),
        }
    }

    fn show_error(&self, message: &str) {
        let error = &self.imp().error;
        error.set_text(message);
        error.set_visible(true);
        error.announce(message, gtk::AccessibleAnnouncementPriority::High);
    }

    fn set_busy(&self, busy: bool) {
        let imp = self.imp();
        imp.busy.set(busy);
        imp.form.set_sensitive(!busy);
        imp.add_button.set_sensitive(!busy);
        imp.add_label.set_visible_child_name(if busy { "spinner" } else { "label" });
    }
}

const CHECKSUM: &str = "Checksum (Optional)";
const MIRRORS: &str = "Mirrors (Optional)";

/// Says in the row itself how its text was understood.
fn describe(row: &adw::EntryRow, title: &str, class: Option<&str>) {
    row.set_title(title);
    for known in ["success", "error"] {
        if class == Some(known) {
            row.add_css_class(known);
        } else {
            row.remove_css_class(known);
        }
    }
}
