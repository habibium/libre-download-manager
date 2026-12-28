//! Adding links, videos, magnet links and torrent files, with all options.

mod form;
mod many;
mod reading;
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
use ldm_ipc::protocol::{ReadLinks, Text};
use ldm_ipc::types::{Link, LinkKind, Settings, format};

use crate::engine::Engine;
use crate::links::Offer;
use crate::space::shortage;
use crate::speed::SpeedLimit;
use crate::times::Moment;
use crate::video::{Stage, VideoSection};
use crate::widgets::is_enter;
use crate::window::Window;
use crate::{checksum, folder, links};
use many::Many;
pub use many::entry as link_entry;
use reading::Reading;
use submit::read_mirrors;
use torrent::{Source, Torrent};

const WIDTH: i32 = 520;
/// Nobody is asked about a link that is still being typed.
const TYPING_PAUSE: Duration = Duration::from_millis(500);

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct AddDialog {
        pub engine: OnceCell<Rc<Engine>>,
        pub window: glib::WeakRef<Window>,
        pub settings: OnceCell<Settings>,
        /// `None` leaves the choice to the engine's settings.
        pub folder: RefCell<Option<PathBuf>>,
        pub busy: Cell<bool>,
        pub closed: Cell<bool>,
        pub torrents: RefCell<Vec<Rc<Torrent>>>,
        pub typing: RefCell<Option<glib::SourceId>>,
        pub reading: RefCell<Reading>,
        /// Where the user expects a video, although the address does not say so.
        pub video_page: RefCell<Option<String>>,

        pub links: gtk::TextView,
        /// Keeps hyphens out of wrapped links.
        pub plain_wrapping: OnceCell<gtk::TextTag>,
        pub error: gtk::Label,
        pub note: gtk::Label,
        pub look: adw::PreferencesGroup,
        pub video: OnceCell<Rc<VideoSection>>,
        pub many: OnceCell<Many>,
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
        pub unpack: adw::SwitchRow,
        pub later: adw::SwitchRow,
        pub moment: OnceCell<Rc<Moment>>,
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
            // Nobody waits for the answers any more.
            if let Some(video) = self.video.get() {
                video.forget();
            }
            self.torrents.take();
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
        let _ = imp.settings.set(settings.clone());
        dialog.build(settings);
        if offer.is_empty() {
            dialog.prefill_from_clipboard();
        } else {
            dialog.add(offer);
        }
        dialog
    }

    fn settings(&self) -> &Settings {
        self.imp().settings.get().expect("set by new()")
    }

    fn video(&self) -> &Rc<VideoSection> {
        self.imp().video.get().expect("set by build()")
    }

    fn text(&self) -> String {
        let buffer = self.imp().links.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).into()
    }

    /// Appends to what is already there.
    pub fn add(&self, offer: Offer) {
        if let ([link], true) = (offer.links.as_slice(), offer.is_for_video) {
            self.imp().video_page.replace(Some(link.clone()));
        }
        if !offer.links.is_empty() {
            let mut lines = links::lines(&self.text());
            for link in offer.links {
                if !lines.contains(&link) {
                    lines.push(link);
                }
            }
            self.imp().links.buffer().set_text(&lines.join("\n"));
            self.read_soon(Duration::ZERO);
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
                    if let Some(window) = dialog.imp().window.upgrade() {
                        window.has_offered(&text);
                    }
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
        let engine = imp.engine.get().unwrap();
        torrent.look(
            engine,
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move || dialog.refresh()
            ),
        );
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
        self.read_soon(TYPING_PAUSE);
    }

    fn read_soon(&self, pause: Duration) {
        if let Some(timer) = self.imp().typing.take() {
            timer.remove();
        }
        let timer = glib::timeout_add_local_once(
            pause,
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move || {
                    dialog.imp().typing.take();
                    glib::spawn_future_local(async move { dialog.read().await });
                }
            ),
        );
        self.imp().typing.replace(Some(timer));
    }

    fn is_read(&self) -> bool {
        self.imp().reading.borrow().text.as_ref() == Some(&self.text())
    }

    /// Asks the engine what the links are.
    async fn read(&self) {
        let text = self.text();
        if self.is_read() {
            return;
        }
        let engine = self.imp().engine.get().unwrap().clone();
        let found = engine.ask::<ReadLinks>(Text { text: text.clone() }).await.unwrap_or_default();
        // If somebody has gone on typing, this is asked once more.
        if self.text() != text || self.imp().closed.get() {
            return;
        }
        self.imp().reading.replace(Reading::new(text, found));
        self.arrange();
    }

    /// Shows a video, the files of torrents or a list, whatever fits the links.
    fn arrange(&self) {
        let imp = self.imp();
        let reading = imp.reading.borrow();
        let magnets: Vec<String> = reading.torrents().iter().map(|link| link.url.clone()).collect();
        let known: Vec<Source> = imp.torrents.borrow().iter().map(|torrent| torrent.source.clone()).collect();
        for source in known {
            if matches!(&source, Source::Link(link) if !magnets.contains(link)) {
                self.forget_torrent(&source);
            }
        }
        for link in magnets {
            let title = torrent::title_of(&link);
            self.show_torrent(Source::Link(link), &title);
        }

        let has_torrents = !imp.torrents.borrow().is_empty();
        let single = reading.single().filter(|_| !has_torrents);
        let video_page = imp.video_page.borrow();
        let is_expected = |link: &Link| match link.kind {
            LinkKind::Media => true,
            LinkKind::Page => video_page.as_ref() == Some(&link.url),
            LinkKind::File | LinkKind::Torrent => false,
        };
        match single {
            Some(link) if is_expected(link) => self.video().look(&link.url),
            _ => self.video().forget(),
        }
        let others = reading.others();
        let others = if single.is_some() || others.len() < 2 { &[] } else { others.as_slice() };
        let settings = self.settings();
        imp.many.get().unwrap().show(others, &settings.categories, &settings.media);
        drop(video_page);
        drop(reading);
        self.refresh();
    }

    /// For a web page that is not known for videos.
    fn look_for_video(&self) {
        let link = self.imp().reading.borrow().single().map(|link| link.url.clone());
        if let Some(link) = link {
            self.imp().video_page.replace(Some(link));
            self.arrange();
            self.imp().links.grab_focus();
        }
    }

    /// The link if there is only one and nothing else.
    fn is_single(&self) -> bool {
        self.imp().reading.borrow().single().is_some() && self.imp().torrents.borrow().is_empty()
    }

    /// Shows only what fits what is going to be added.
    fn refresh(&self) {
        let imp = self.imp();
        let torrents = imp.torrents.borrow();
        let reading = imp.reading.borrow();
        let (stage, is_single) = (self.video().stage(), self.is_single());
        let kind = reading.single().map(|link| link.kind).filter(|_| is_single);

        imp.look.set_visible(kind == Some(LinkKind::Page) && stage == Stage::Idle);
        imp.torrents_group.set_visible(!torrents.is_empty());
        imp.torrents_group.set_title(if torrents.len() == 1 {
            "Files in the Torrent"
        } else {
            "Files in the Torrents"
        });
        imp.note.set_visible(reading.left_out > 0 && !imp.busy.get());
        if reading.left_out > 0 {
            imp.note.set_text(&match reading.left_out {
                1 => "One line has no link and is left out".to_owned(),
                count => format!("{count} lines have no link and are left out"),
            });
        }

        let is_video = matches!(stage, Stage::Looking | Stage::Found | Stage::NeedsPrograms);
        let only_torrents = !torrents.is_empty() && reading.others().is_empty();
        // One name, checksum or list of mirrors cannot fit several files.
        imp.name.set_visible(is_single && !self.video().is_playlist());
        for row in [&imp.checksum, &imp.mirrors] {
            row.set_visible(is_single && !is_video);
        }
        imp.unpack.set_visible(!is_video);
        // Peers decide how many connections there are.
        imp.connections.get().unwrap().set_visible(!only_torrents);

        imp.add_button.set_sensitive(self.can_add());
        self.check_space(torrents.iter().map(|torrent| torrent.size()).sum());
    }

    fn can_add(&self) -> bool {
        let imp = self.imp();
        if imp.busy.get() {
            return false;
        }
        let torrents = imp.torrents.borrow();
        let has_files = torrents.iter().any(|torrent| matches!(torrent.source, Source::File(_)));
        if !self.is_read() {
            return has_files || !self.text().trim().is_empty();
        }
        let reading = imp.reading.borrow();
        if reading.links.is_empty() && !has_files {
            return false;
        }
        let is_media = reading.single().is_some_and(|link| link.kind == LinkKind::Media);
        let is_refused = match self.video().stage() {
            Stage::Found => self.video().has_nothing_chosen(),
            // A page can still be fetched as it is.
            Stage::NeedsPrograms | Stage::Failed => is_media,
            Stage::Idle | Stage::Looking | Stage::NoVideo => false,
        };
        let is_undecided = torrents.iter().any(|torrent| torrent.has_nothing_chosen());
        let is_list = reading.others().len() > 1;
        let has_no_links = is_list && torrents.is_empty() && imp.many.get().unwrap().chosen().is_empty();
        !is_refused && !is_undecided && !has_no_links
    }

    fn check_space(&self, needed: u64) {
        let imp = self.imp();
        if needed == 0 {
            return imp.space.set_visible(false);
        }
        let folder = imp.folder.borrow().clone().unwrap_or_else(|| self.settings().download_dir.clone());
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
            Err(_) => ("Mirrors: only links are possible".into(), Some("error")),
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
                let row = self.imp().folder_row.get().unwrap();
                row.set_subtitle(&folder::display(&folder));
                // All of them go there now.
                row.set_title("Folder");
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
