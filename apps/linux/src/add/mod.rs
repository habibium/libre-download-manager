//! Adding links, magnet links and torrent files, with a choice of files and all options.

mod torrent;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, gio, glib};
use ldm_ipc::types::{AddRequest, DownloadId, Settings, format};

use crate::engine::Engine;
use crate::links::{Offer, is_magnet, is_web_link};
use crate::menus::{PRIORITIES, priority_label};
use crate::preferred_width::PreferredWidth;
use crate::space::shortage;
use crate::speed::SpeedLimit;
use crate::widgets::{give_natural_height, is_enter, spin_row};
use crate::window::Window;
use crate::{checksum, folder, links};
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

/// Something that is about to be added, and how to name it if that fails.
struct Item {
    name: String,
    /// `None` for a line of text.
    torrent: Option<Source>,
    request: AddRequest,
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

    fn build(&self, settings: &Settings) {
        let imp = self.imp();
        self.set_up_links();
        let links_frame = gtk::ScrolledWindow::builder()
            .child(&imp.links)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(84)
            .max_content_height(180)
            .propagate_natural_height(true)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["card"])
            .build();

        imp.error.set_wrap(true);
        imp.error.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        imp.error.set_xalign(0.0);
        imp.error.set_selectable(true);
        imp.error.set_margin_top(6);
        imp.error.add_css_class("error");
        imp.error.set_visible(false);

        let open = gtk::Button::builder()
            .label("Torrent _File…")
            .use_underline(true)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        open.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.pick_torrents()
        ));
        let links_group = adw::PreferencesGroup::builder()
            .title("Links")
            .description("Web or magnet links, each on its own line")
            .header_suffix(&open)
            .build();
        links_group.add(&links_frame);
        links_group.add(&imp.error);
        imp.torrents_group.set_title("Files in the Torrent");
        imp.torrents_group.set_visible(false);

        let file_group = self.build_file_group(settings);
        let options_group = self.build_options(settings);

        imp.form.set_orientation(gtk::Orientation::Vertical);
        imp.form.set_spacing(18);
        imp.form.set_margin_top(6);
        imp.form.set_margin_bottom(18);
        imp.form.set_margin_start(12);
        imp.form.set_margin_end(12);
        for group in [&links_group, &imp.torrents_group, &file_group, &options_group] {
            imp.form.append(group);
        }

        let scroller = gtk::ScrolledWindow::builder()
            .child(&imp.form)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .build();
        give_natural_height(&scroller);
        let view = adw::ToolbarView::builder().content(&scroller).build();
        view.add_top_bar(&self.build_header());
        let page = adw::Bin::builder().child(&view).build();
        page.set_layout_manager(Some(PreferredWidth::new(WIDTH)));
        self.set_child(Some(&page));
        self.set_default_widget(Some(&imp.add_button));
        self.set_focus(Some(&imp.links));
        self.accept_drops();
    }

    fn set_up_links(&self) {
        let imp = self.imp();
        imp.links.add_css_class("links");
        imp.links.set_wrap_mode(gtk::WrapMode::Char);
        imp.links.set_accepts_tab(false);
        imp.links.set_input_purpose(gtk::InputPurpose::Url);
        imp.links.set_top_margin(12);
        imp.links.set_bottom_margin(12);
        imp.links.set_left_margin(12);
        imp.links.set_right_margin(12);
        imp.links.update_property(&[gtk::accessible::Property::Label("Links")]);
        let plain_wrapping = imp.links.buffer().create_tag(None, &[("insert-hyphens", &false)]);
        let _ = imp.plain_wrapping.set(plain_wrapping.expect("an anonymous tag is always new"));
        imp.links.buffer().connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.links_changed()
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| dialog.key_pressed(key, modifiers)
        ));
        imp.links.add_controller(keys);
    }

    fn build_file_group(&self, settings: &Settings) -> adw::PreferencesGroup {
        let imp = self.imp();
        imp.name.set_title("File Name (Optional)");
        imp.name.connect_entry_activated(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.submit()
        ));
        let folder_row = folder::row(
            "Folder",
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |folder| dialog.folder_picked(folder)
            ),
        );
        folder_row.set_subtitle(&folder::display(&settings.download_dir));
        imp.priority.set_title("Priority");
        imp.priority.set_subtitle("High ones start first and get most of a limited speed");
        imp.priority.set_model(Some(&gtk::StringList::new(&PRIORITIES.map(priority_label))));
        imp.priority.set_selected(1);
        imp.space.set_xalign(0.0);
        imp.space.set_wrap(true);
        imp.space.set_margin_top(6);
        imp.space.add_css_class("warning");
        imp.space.set_visible(false);

        let group = adw::PreferencesGroup::new();
        group.add(&folder_row);
        group.add(&imp.priority);
        group.add(&imp.space);
        let _ = imp.folder_row.set(folder_row);
        group
    }

    fn build_options(&self, settings: &Settings) -> adw::PreferencesGroup {
        let imp = self.imp();
        let highest = f64::from(Settings::MAX_CONNECTIONS);
        let adjustment = gtk::Adjustment::new(settings.connections.into(), 1.0, highest, 1.0, 4.0, 0.0);
        let connections = spin_row("Connections", &adjustment);
        let speed = SpeedLimit::new("Limit Speed", "");
        imp.checksum.set_title(CHECKSUM);
        imp.checksum.connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.checksum_changed()
        ));
        imp.mirrors.set_title(MIRRORS);
        imp.mirrors.connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.mirrors_changed()
        ));
        imp.paused.set_title("Start Paused");
        imp.paused.set_subtitle("Waits in the list until you resume it");

        imp.options.set_title("More Options");
        imp.options.add_row(&imp.name);
        imp.options.add_row(&connections);
        imp.options.add_row(&speed.toggle);
        imp.options.add_row(&speed.value);
        imp.options.add_row(&imp.checksum);
        imp.options.add_row(&imp.mirrors);
        imp.options.add_row(&imp.paused);
        let group = adw::PreferencesGroup::new();
        group.add(&imp.options);
        let _ = imp.connections.set(connections);
        let _ = imp.speed.set(speed);
        group
    }

    fn build_header(&self) -> adw::HeaderBar {
        let imp = self.imp();
        let cancel = gtk::Button::with_mnemonic("_Cancel");
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                dialog.close();
            }
        ));
        imp.add_label.add_named(&gtk::Label::with_mnemonic("_Add"), Some("label"));
        let spinner = adw::Spinner::new();
        spinner.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Label("Adding")]);
        imp.add_label.add_named(&spinner, Some("spinner"));
        imp.add_button.set_child(Some(&imp.add_label));
        imp.add_button.add_css_class("suggested-action");
        imp.add_button.set_sensitive(false);
        imp.add_button.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.submit()
        ));
        let header =
            adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
        header.pack_start(&cancel);
        header.pack_end(&imp.add_button);
        header
    }

    fn accept_drops(&self) {
        let target = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY | gdk::DragAction::LINK);
        target.set_types(&[gdk::FileList::static_type()]);
        target.connect_drop(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                let offer = links::dropped(value);
                let is_welcome = !offer.is_empty();
                dialog.add(offer);
                is_welcome
            }
        ));
        self.add_controller(target);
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

    // Adding

    /// Options for all of them. An error says which one is wrong.
    fn options(&self) -> Result<AddRequest, String> {
        let imp = self.imp();
        let connections = imp.connections.get().unwrap().value() as u32;
        let mut options = AddRequest {
            directory: imp.folder.borrow().clone(),
            connections: Some(connections)
                .filter(|&connections| connections != imp.default_connections.get()),
            speed_limit: imp.speed.get().unwrap().get(),
            priority: PRIORITIES.get(imp.priority.selected() as usize).copied().unwrap_or_default(),
            start_paused: imp.paused.is_active(),
            ..AddRequest::default()
        };
        if self.single_link().is_some() {
            options.filename = Some(imp.name.text().trim().to_owned()).filter(|name| !name.is_empty());
            options.checksum = checksum::read(&imp.checksum.text())
                .map_err(|problem| format!("The checksum is not complete: {problem}"))?
                .map(|checksum| checksum.value);
            options.mirrors = read_mirrors(&imp.mirrors.text())?;
        }
        Ok(options)
    }

    fn items(&self, options: &AddRequest) -> Vec<Item> {
        let with_options = |request: AddRequest| AddRequest {
            url: request.url,
            torrent: request.torrent,
            files: request.files,
            ..options.clone()
        };
        let torrents = self.imp().torrents.borrow();
        let known = |link: &str| {
            torrents
                .iter()
                .find(|torrent| matches!(&torrent.source, Source::Magnet(magnet) if magnet == link))
        };
        let links = links::lines(&self.text()).into_iter().map(|link| {
            let request = known(&link).map_or_else(|| AddRequest::new(link.as_str()), |it| it.request());
            Item { name: link, torrent: None, request: with_options(request) }
        });
        let files = torrents.iter().filter(|torrent| matches!(torrent.source, Source::File(_)));
        let files = files.map(|torrent| Item {
            name: torrent.name(),
            torrent: Some(torrent.source.clone()),
            request: with_options(torrent.request()),
        });
        links.chain(files).collect()
    }

    fn submit(&self) {
        let imp = self.imp();
        if imp.busy.get() || !imp.add_button.is_sensitive() {
            return;
        }
        imp.connections.get().unwrap().update();
        imp.speed.get().unwrap().commit();
        imp.error.set_visible(false);
        let options = match self.options() {
            Ok(options) => options,
            Err(message) => {
                imp.options.set_expanded(true);
                return self.show_error(&message);
            }
        };
        let items = self.items(&options);
        let total = items.len();
        // A text field that is switched off with the focus in it does not notice, and GTK warns.
        self.set_focus(gtk::Widget::NONE);
        self.set_busy(true);

        let engine = imp.engine.get().unwrap().clone();
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = dialog)]
            self,
            async move {
                let mut failures = Vec::new();
                let mut newest = None;
                for Item { name, torrent, request } in items {
                    if dialog.imp().closed.get() {
                        break;
                    }
                    match engine.add(request).await {
                        Ok(info) => {
                            newest = Some(info.id);
                            if let Some(window) = dialog.imp().window.upgrade() {
                                window.added(info.id);
                            }
                            if let Some(source) = torrent {
                                dialog.forget_torrent(&source);
                            }
                        }
                        Err(message) => failures.push(Failure { name, is_link: torrent.is_none(), message }),
                    }
                }
                dialog.finished(total, newest, &failures);
            }
        ));
    }

    fn finished(&self, total: usize, newest: Option<DownloadId>, failures: &[Failure]) {
        let imp = self.imp();
        let window = imp.window.upgrade();
        if let (Some(window), Some(id)) = (&window, newest) {
            window.reveal(id);
        }
        if failures.is_empty() {
            self.force_close();
            return;
        }
        if imp.closed.get() {
            if let Some(window) = window {
                window.show_message(&failures[0].message);
            }
            return;
        }
        self.set_busy(false);
        if failures.len() < total {
            let left = failures.iter().filter(|failure| failure.is_link);
            let left: Vec<&str> = left.map(|failure| failure.name.as_str()).collect();
            imp.links.buffer().set_text(&left.join("\n"));
        }
        self.refresh();
        self.show_error(&describe_failures(total, failures));
        imp.links.grab_focus();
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

struct Failure {
    name: String,
    /// It has a line in the text.
    is_link: bool,
    message: String,
}

fn read_mirrors(text: &str) -> Result<Vec<String>, String> {
    let mirrors: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    match mirrors.iter().find(|mirror| !is_web_link(mirror)) {
        Some(wrong) => Err(format!("“{wrong}” is not a web link, so it cannot be a mirror")),
        None => Ok(mirrors),
    }
}

/// Names the links only if there is more than one it could be about.
fn describe_failures(total: usize, failures: &[Failure]) -> String {
    const SHOWN: usize = 3;
    if total == 1 {
        return failures[0].message.clone();
    }
    let mut lines = vec![format!("{} of {total} downloads could not be added:", failures.len())];
    lines.extend(failures.iter().take(SHOWN).map(|failure| format!("{}: {}", failure.name, failure.message)));
    if failures.len() > SHOWN {
        lines.push(format!("… and {} more", failures.len() - SHOWN));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failures(count: usize) -> Vec<Failure> {
        let failure = |n| Failure {
            name: format!("ftp://a.test/{n}"),
            is_link: true,
            message: "Unsupported address".into(),
        };
        (1..=count).map(failure).collect()
    }

    #[test]
    fn mirrors_are_web_links() {
        assert_eq!(read_mirrors(" https://a.test/x\nhttp://b.test/x ").unwrap().len(), 2);
        assert!(read_mirrors("").unwrap().is_empty());
        assert!(read_mirrors("https://a.test/x ftp://b.test/x").unwrap_err().contains("ftp://b.test/x"));
    }

    #[test]
    fn a_single_failure_needs_no_link() {
        assert_eq!(describe_failures(1, &failures(1)), "Unsupported address");
    }

    #[test]
    fn several_failures_are_listed_but_not_endlessly() {
        assert_eq!(
            describe_failures(4, &failures(1)),
            "1 of 4 downloads could not be added:\nftp://a.test/1: Unsupported address"
        );
        let text = describe_failures(9, &failures(5));
        assert_eq!(text.lines().count(), 5);
        assert!(text.ends_with("… and 2 more"));
    }
}
