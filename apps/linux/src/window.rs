use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use async_channel::Receiver;
use gtk::{gdk, gio, glib};
use ldm_ipc::Notification;
use ldm_ipc::protocol::{
    Cancel, ClearFinished, Empty, Id, Method, Pause, PauseAll, Remove, RemoveDownload, Resume,
};
use ldm_ipc::protocol::{ResumeAll, SetSpeedLimit, SpeedLimit as SpeedLimitParams};
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, EngineEvent, Settings, Snapshot};

use crate::add_dialog::AddDialog;
use crate::application::Application;
use crate::engine::{Engine, Message};
use crate::model::{Download, Downloads};
use crate::preferences::PreferencesDialog;
use crate::row::DownloadRow;
use crate::speed::SpeedLimit;
use crate::{APP_ID, links};

/// Progress of all downloads is drawn together, at the rate the engine reports it.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// Starting the engine usually takes less, and then a spinner would only flash.
const SPINNER_DELAY: Duration = Duration::from_millis(500);
const NARROW: &str = "max-width: 500sp";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Active,
    Finished,
}

impl Filter {
    fn from_name(name: &str) -> Self {
        match name {
            "active" => Self::Active,
            "finished" => Self::Finished,
            _ => Self::All,
        }
    }

    fn accepts(self, state: DownloadState) -> bool {
        match self {
            Self::All => true,
            Self::Active => !state.is_finished(),
            Self::Finished => state.is_finished(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Connection {
    /// No answer yet, and none refused either.
    #[default]
    Starting,
    Connected,
    Lost,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Window {
        pub engine: OnceCell<Rc<Engine>>,
        pub downloads: Downloads,
        pub settings: RefCell<Option<Settings>>,
        pub connection: Cell<Connection>,
        pub slow_start: Cell<bool>,
        /// Newest progress per download that is not drawn yet.
        pub progress: RefCell<HashMap<DownloadId, DownloadInfo>>,
        pub progress_scheduled: Cell<bool>,
        /// Links to offer once the settings are known.
        pub waiting_links: RefCell<Option<Vec<String>>>,
        pub add_dialog: glib::WeakRef<AddDialog>,
        pub preferences: glib::WeakRef<PreferencesDialog>,

        pub filter_choice: Cell<Filter>,
        pub search: RefCell<String>,
        pub filter: OnceCell<gtk::CustomFilter>,
        pub visible_downloads: OnceCell<gtk::FilterListModel>,
        pub to_reveal: Cell<Option<DownloadId>>,
        pub narrow: Cell<bool>,

        pub toasts: adw::ToastOverlay,
        pub view: adw::ToolbarView,
        pub header: adw::HeaderBar,
        pub title: adw::WindowTitle,
        pub filter_toggles: adw::ToggleGroup,
        pub filter_bar: adw::Bin,
        pub search_button: gtk::ToggleButton,
        pub search_bar: gtk::SearchBar,
        pub search_entry: gtk::SearchEntry,
        pub menu_button: gtk::MenuButton,
        pub banner: OnceCell<adw::Banner>,
        pub pages: gtk::Stack,
        pub list: OnceCell<gtk::ListView>,
        pub failed_page: adw::StatusPage,
        pub retry_button: gtk::Button,
        pub no_match_page: adw::StatusPage,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Window {
        const NAME: &'static str = "LdmWindow";
        type Type = super::Window;
        type ParentType = adw::ApplicationWindow;
    }

    impl ObjectImpl for Window {}
    impl WidgetImpl for Window {}
    impl WindowImpl for Window {}
    impl ApplicationWindowImpl for Window {}
    impl AdwApplicationWindowImpl for Window {}
}

glib::wrapper! {
    pub struct Window(ObjectSubclass<imp::Window>)
        @extends adw::ApplicationWindow, gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget,
            gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl Window {
    pub fn new(app: &Application, engine: Rc<Engine>, messages: Receiver<Message>) -> Self {
        let window: Self = glib::Object::builder()
            .property("application", app)
            .property("title", "Libre Download Manager")
            .property("icon-name", APP_ID)
            .property("default-width", 760)
            .property("default-height", 600)
            .property("width-request", 360)
            .property("height-request", 294)
            .build();
        let _ = window.imp().engine.set(engine);
        window.set_up_actions();
        window.build();
        window.refresh();
        window.listen(messages);
        window
    }

    /// Opening the app again is a request to have the engine back.
    pub fn reconnect_if_lost(&self) {
        if self.imp().connection.get() == Connection::Lost {
            self.engine().retry_now();
        }
    }

    fn engine(&self) -> &Rc<Engine> {
        self.imp().engine.get().expect("set by new()")
    }

    fn list(&self) -> &gtk::ListView {
        self.imp().list.get().expect("set by build()")
    }

    // Layout

    fn build(&self) {
        let imp = self.imp();
        let toggles = &imp.filter_toggles;
        for (name, label) in [("all", "All"), ("active", "Active"), ("finished", "Finished")] {
            toggles.add(adw::Toggle::builder().name(name).label(label).build());
        }
        toggles.set_active_name(Some("all"));
        toggles.set_halign(gtk::Align::Center);
        toggles.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Label("Show")]);
        toggles.connect_active_name_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |toggles| {
                window.imp().filter_choice.set(Filter::from_name(&toggles.active_name().unwrap_or_default()));
                window.refilter();
            }
        ));

        let add_button = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Add Download")
            .action_name("win.add")
            .build();
        imp.menu_button.set_icon_name("open-menu-symbolic");
        imp.menu_button.set_tooltip_text(Some("Main Menu"));
        imp.menu_button.set_primary(true);
        imp.menu_button.set_menu_model(Some(&main_menu()));
        imp.search_button.set_icon_name("system-search-symbolic");
        imp.search_button.set_tooltip_text(Some("Search"));
        imp.header.pack_start(&add_button);
        imp.header.pack_end(&imp.menu_button);
        imp.header.pack_end(&imp.search_button);

        imp.search_entry.set_placeholder_text(Some("Search downloads"));
        imp.search_entry.set_hexpand(true);
        imp.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |entry| {
                window.imp().search.replace(entry.text().trim().to_lowercase());
                window.refilter();
            }
        ));
        imp.search_bar
            .set_child(Some(&adw::Clamp::builder().maximum_size(400).child(&imp.search_entry).build()));
        imp.search_bar.connect_entry(&imp.search_entry);
        imp.search_bar.set_key_capture_widget(Some(&imp.view));
        imp.search_bar
            .bind_property("search-mode-enabled", &imp.search_button, "active")
            .bidirectional()
            .sync_create()
            .build();

        let banner = adw::Banner::builder().use_markup(false).build();
        banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.engine().retry_now()
        ));

        imp.filter_bar.set_margin_top(6);
        imp.filter_bar.set_margin_bottom(6);

        imp.view.add_top_bar(&imp.header);
        imp.view.add_top_bar(&banner);
        imp.view.add_top_bar(&imp.search_bar);
        imp.view.add_bottom_bar(&imp.filter_bar);
        imp.view.set_content(Some(&imp.pages));
        let _ = imp.banner.set(banner);

        self.build_pages();
        imp.toasts.set_child(Some(&imp.view));
        self.set_content(Some(&imp.toasts));

        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse(NARROW).expect("valid condition"));
        for (is_narrow, signal) in [(true, "apply"), (false, "unapply")] {
            narrow.connect_closure(
                signal,
                false,
                glib::closure_local!(
                    #[weak(rename_to = window)]
                    self,
                    move |_: adw::Breakpoint| {
                        window.imp().narrow.set(is_narrow);
                        window.refresh();
                    }
                ),
            );
        }
        self.add_breakpoint(narrow);

        self.accept_dropped_links();
        self.add_controller(shortcuts(gtk::ShortcutScope::Local, &[("<Control>v", "win.paste")]));
        self.connect_suspended_notify(|window| window.draw_progress());
    }

    fn build_pages(&self) {
        let imp = self.imp();
        let add_button = gtk::Button::builder()
            .label("_Add Download")
            .use_underline(true)
            .action_name("win.add")
            .halign(gtk::Align::Center)
            .css_classes(["pill", "suggested-action"])
            .build();
        let empty_page = adw::StatusPage::builder()
            .icon_name("folder-download-symbolic")
            .title("No Downloads")
            .description("Paste a link or drop it here")
            .child(&add_button)
            .build();

        let spinner = adw::SpinnerPaintable::new(None::<&gtk::Widget>);
        let starting_page = adw::StatusPage::builder().paintable(&spinner).title("Starting…").build();
        spinner.set_widget(Some(&starting_page));

        imp.retry_button.set_use_underline(true);
        imp.retry_button.set_halign(gtk::Align::Center);
        imp.retry_button.add_css_class("pill");
        imp.retry_button.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.engine().retry_now()
        ));
        imp.failed_page.set_icon_name(Some("dialog-error-symbolic"));
        imp.failed_page.set_child(Some(&imp.retry_button));

        let list_page = gtk::ScrolledWindow::builder()
            .child(&adw::ClampScrollable::builder().child(&self.build_list()).maximum_size(860).build())
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();

        imp.pages.add_named(&adw::Bin::new(), Some("blank"));
        imp.pages.add_named(&starting_page, Some("starting"));
        imp.pages.add_named(&imp.failed_page, Some("failed"));
        imp.pages.add_named(&empty_page, Some("empty"));
        imp.pages.add_named(&imp.no_match_page, Some("no-match"));
        imp.pages.add_named(&list_page, Some("list"));
    }

    fn build_list(&self) -> gtk::ListView {
        let imp = self.imp();
        let filter = gtk::CustomFilter::new(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |item| {
                let info = item.downcast_ref::<Download>().expect("the store holds downloads").info();
                let search = window.imp().search.borrow();
                window.imp().filter_choice.get().accepts(info.state)
                    && (search.is_empty() || info.filename.to_lowercase().contains(search.as_str()))
            }
        ));
        let visible = gtk::FilterListModel::new(Some(imp.downloads.store().clone()), Some(filter.clone()));

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            item.set_child(Some(&DownloadRow::default()));
        });
        factory.connect_bind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            let download = item.item().and_downcast::<Download>().expect("the store holds downloads");
            item.child().and_downcast::<DownloadRow>().expect("set in setup").bind(&download, item);
        });
        factory.connect_unbind(|_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().expect("a list item");
            item.child().and_downcast::<DownloadRow>().expect("set in setup").unbind();
        });

        let list = gtk::ListView::builder()
            .model(&gtk::NoSelection::new(Some(visible.clone())))
            .factory(&factory)
            .tab_behavior(gtk::ListTabBehavior::Item)
            .css_classes(["navigation-sidebar"])
            .build();
        list.update_property(&[gtk::accessible::Property::Label("Downloads")]);
        list.connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, position| {
                let download =
                    window.imp().visible_downloads.get().unwrap().item(position).and_downcast::<Download>();
                if let Some(info) = download.map(|download| download.info()) {
                    window.activate(&info);
                }
            }
        ));
        list.add_controller(shortcuts(
            gtk::ShortcutScope::Local,
            &[
                ("Delete", "win.remove-focused"),
                ("KP_Delete", "win.remove-focused"),
                ("Menu", "win.focused-menu"),
                ("<Shift>F10", "win.focused-menu"),
            ],
        ));

        let _ = imp.filter.set(filter);
        let _ = imp.visible_downloads.set(visible);
        let _ = imp.list.set(list.clone());
        list
    }

    fn accept_dropped_links(&self) {
        let target = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY | gdk::DragAction::LINK);
        target.set_types(&[glib::Type::STRING, gdk::FileList::static_type()]);
        target.connect_accept(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |target, drop| {
                window.visible_dialog().is_none()
                    && target.formats().is_some_and(|ours| ours.match_(&drop.formats()))
            }
        ));
        target.connect_drop(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                let text = match value.get::<gdk::FileList>() {
                    Ok(list) => {
                        list.files().iter().map(|file| file.uri().to_string()).collect::<Vec<_>>().join("\n")
                    }
                    Err(_) => value.get::<String>().unwrap_or_default(),
                };
                window.offer(links::find(&text), "This is not a web link")
            }
        ));
        self.add_controller(target);
    }

    // Engine

    fn listen(&self, messages: Receiver<Message>) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                while let Ok(message) = messages.recv().await {
                    window.receive(message);
                }
            }
        ));
        glib::timeout_add_local_once(
            SPINNER_DELAY,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move || {
                    window.imp().slow_start.set(true);
                    window.refresh();
                }
            ),
        );
    }

    fn receive(&self, message: Message) {
        match message {
            Message::Notification(notification) => self.receive_notification(*notification),
            Message::Lost(error) => {
                self.disconnected("Cannot Reach the Download Engine", &error, "_Try Again");
            }
            Message::Stopped => {
                self.disconnected(
                    "Download Engine Stopped",
                    "The download engine was stopped",
                    "_Start Again",
                );
            }
        }
    }

    fn disconnected(&self, title: &str, details: &str, action: &str) {
        let imp = self.imp();
        let banner = imp.banner.get().unwrap();
        banner.set_title(details);
        banner.set_button_label(Some(action));
        imp.failed_page.set_title(title);
        imp.failed_page.set_description(Some(&glib::markup_escape_text(details)));
        imp.retry_button.set_label(action);
        imp.connection.set(Connection::Lost);
        self.refresh();
    }

    fn receive_notification(&self, notification: Notification) {
        let imp = self.imp();
        match notification {
            Notification::Snapshot(Snapshot { downloads, settings }) => {
                imp.progress.borrow_mut().clear();
                imp.downloads.replace_all(downloads);
                imp.connection.set(Connection::Connected);
                self.settings_changed(settings);
                self.refilter();
                if let Some(links) = imp.waiting_links.take() {
                    self.open_add_dialog(links);
                }
            }
            Notification::Event(event) => self.receive_event(event),
            // Arrives as `Message::Stopped`.
            Notification::Shutdown => {}
        }
    }

    fn receive_event(&self, event: EngineEvent) {
        let imp = self.imp();
        match event {
            EngineEvent::Updated(info) if imp.downloads.is_mere_progress(&info) => {
                imp.progress.borrow_mut().insert(info.id, info);
                self.schedule_progress();
            }
            EngineEvent::Added(info) | EngineEvent::Updated(info) => {
                imp.progress.borrow_mut().remove(&info.id);
                imp.downloads.upsert(info);
                self.refilter();
                self.reveal_added();
            }
            EngineEvent::Removed(id) => {
                imp.progress.borrow_mut().remove(&id);
                imp.downloads.remove(id);
                self.refresh();
            }
            EngineEvent::Settings(settings) => self.settings_changed(settings),
        }
    }

    fn schedule_progress(&self) {
        if self.imp().progress_scheduled.replace(true) {
            return;
        }
        glib::timeout_add_local_once(
            PROGRESS_INTERVAL,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move || {
                    window.imp().progress_scheduled.set(false);
                    window.draw_progress();
                }
            ),
        );
    }

    fn draw_progress(&self) {
        // Nobody sees it. The latest state is drawn once the window is visible again.
        if self.is_suspended() {
            return;
        }
        for (_, info) in self.imp().progress.take() {
            self.imp().downloads.upsert(info);
        }
    }

    fn settings_changed(&self, settings: Settings) {
        if let Some(preferences) = self.imp().preferences.upgrade() {
            preferences.settings_changed(&settings);
        }
        self.imp().settings.replace(Some(settings));
    }

    fn send<M: Method>(&self, params: M::Params)
    where
        M::Params: Clone + Send + 'static,
        M::Output: Send + 'static,
    {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let engine = window.engine().clone();
                if let Err(message) = engine.call::<M>(params).await {
                    window.show_message(&message);
                }
            }
        ));
    }

    // State shown in the window

    fn refilter(&self) {
        self.imp().filter.get().unwrap().changed(gtk::FilterChange::Different);
        self.refresh();
    }

    fn refresh(&self) {
        let imp = self.imp();
        let downloads = &imp.downloads;
        let empty = downloads.is_empty();
        let connection = imp.connection.get();

        let page = match connection {
            Connection::Starting if imp.slow_start.get() => "starting",
            Connection::Starting => "blank",
            Connection::Lost if empty => "failed",
            _ if empty => "empty",
            _ if imp.visible_downloads.get().unwrap().n_items() == 0 => "no-match",
            _ => "list",
        };
        if page == "no-match" {
            self.describe_no_match();
        }
        imp.pages.set_visible_child_name(page);
        imp.banner.get().unwrap().set_revealed(connection == Connection::Lost && !empty);

        if empty {
            imp.search_bar.set_search_mode(false);
            imp.filter_toggles.set_active_name(Some("all"));
        }
        imp.search_button.set_visible(!empty);
        self.place_filter(!empty);

        self.enable("add", connection == Connection::Connected);
        self.enable("search", !empty);
        self.enable("preferences", imp.settings.borrow().is_some());
        self.enable("pause-all", downloads.any(|info| info.state.can_pause()));
        self.enable("resume-all", downloads.any(|info| info.state == DownloadState::Paused));
        self.enable("clear-finished", downloads.any(|info| info.state.is_finished()));
    }

    /// In the header bar while there is room, otherwise at the bottom.
    fn place_filter(&self, shown: bool) {
        let imp = self.imp();
        let in_header = shown && !imp.narrow.get();
        let in_bar = shown && imp.narrow.get();
        // The full name does not fit next to all the buttons.
        imp.title.set_title(if in_bar { "Downloads" } else { "Libre Download Manager" });
        let is_in_header = imp.header.title_widget().as_ref() == Some(imp.filter_toggles.upcast_ref());
        if is_in_header != in_header || imp.header.title_widget().is_none() {
            if in_header {
                imp.filter_bar.set_child(gtk::Widget::NONE);
                imp.header.set_title_widget(Some(&imp.filter_toggles));
            } else {
                imp.header.set_title_widget(Some(&imp.title));
            }
        }
        if in_bar && imp.filter_toggles.parent().is_none() {
            imp.filter_bar.set_child(Some(&imp.filter_toggles));
        }
        imp.view.set_reveal_bottom_bars(in_bar);
    }

    fn describe_no_match(&self) {
        let imp = self.imp();
        let (icon, title, description) = match imp.filter_choice.get() {
            _ if !imp.search.borrow().is_empty() => {
                ("system-search-symbolic", "No Results Found", Some("Try a different search"))
            }
            Filter::Active => ("folder-download-symbolic", "No Active Downloads", None),
            _ => ("folder-download-symbolic", "No Finished Downloads", None),
        };
        imp.no_match_page.set_icon_name(Some(icon));
        imp.no_match_page.set_title(title);
        imp.no_match_page.set_description(description);
    }

    fn enable(&self, action: &str, enabled: bool) {
        let action = self.lookup_action(action).and_downcast::<gio::SimpleAction>();
        action.expect("registered in set_up_actions()").set_enabled(enabled);
    }

    pub fn show_message(&self, message: &str) {
        self.imp().toasts.add_toast(adw::Toast::builder().title(message).use_markup(false).build());
    }

    /// Brings a download that was just added on screen. Its event comes over another
    /// connection than the answer to `download.add`, so it may not be in the list yet.
    pub fn reveal(&self, id: DownloadId) {
        let imp = self.imp();
        imp.search_bar.set_search_mode(false);
        if imp.filter_choice.get() == Filter::Finished {
            imp.filter_toggles.set_active_name(Some("all"));
        }
        imp.to_reveal.set(Some(id));
        self.reveal_added();
    }

    fn reveal_added(&self) {
        let imp = self.imp();
        if imp.to_reveal.get().is_some_and(|id| imp.downloads.get(id).is_some()) {
            imp.to_reveal.set(None);
            // The newest download comes first.
            self.list().scroll_to(0, gtk::ListScrollFlags::NONE, None);
        }
    }

    // Actions

    fn set_up_actions(&self) {
        let simple = |name: &str, run: fn(&Self)| {
            gio::ActionEntry::builder(name).activate(move |window: &Self, _, _| run(window)).build()
        };
        self.add_action_entries([
            simple("add", |window| window.open_add_dialog(Vec::new())),
            simple("paste", Self::paste),
            simple("search", |window| {
                window.imp().search_bar.set_search_mode(true);
                window.imp().search_entry.grab_focus();
            }),
            simple("show-menu", |window| window.imp().menu_button.popup()),
            simple("pause-all", |window| window.send::<PauseAll>(Empty {})),
            simple("resume-all", |window| window.send::<ResumeAll>(Empty {})),
            simple("clear-finished", Self::clear_finished),
            simple("preferences", Self::open_preferences),
            simple("shortcuts", |window| shortcuts_dialog().present(Some(window))),
            simple("about", |window| about_dialog().present(Some(window))),
            simple("stop-engine", Self::stop_engine),
            simple("remove-focused", |window| {
                if let Some(info) = window.focused_row().and_then(|row| row.info()) {
                    window.remove(&info);
                }
            }),
            simple("focused-menu", |window| {
                if let Some(row) = window.focused_row() {
                    row.open_context_menu(None);
                }
            }),
        ]);

        let on_download = |name: &str, run: fn(&Self, &DownloadInfo)| {
            gio::ActionEntry::builder(name)
                .parameter_type(Some(&DownloadId::static_variant_type()))
                .activate(move |window: &Self, _, id| {
                    let id = id.and_then(|id| id.get::<DownloadId>());
                    if let Some(info) = id.and_then(|id| window.imp().downloads.get(id)) {
                        run(window, &info);
                    }
                })
                .build()
        };
        self.add_action_entries([
            on_download("pause", |window, info| window.send::<Pause>(Id { id: info.id })),
            on_download("resume", |window, info| window.send::<Resume>(Id { id: info.id })),
            on_download("cancel", Self::cancel),
            on_download("remove", Self::remove),
            on_download("delete-file", Self::delete_file),
            on_download("open", Self::open_file),
            on_download("show-in-folder", Self::show_in_folder),
            on_download("limit-speed", Self::limit_speed),
            on_download("copy-link", |window, info| {
                window.clipboard().set_text(&info.url);
                window.show_message("Link copied");
            }),
        ]);
    }

    fn focused_row(&self) -> Option<DownloadRow> {
        self.list().focus_child()?.first_child().and_downcast()
    }

    /// Double click or Enter on a row.
    fn activate(&self, info: &DownloadInfo) {
        if info.state == DownloadState::Completed {
            self.open_file(info);
        } else if info.state.can_pause() {
            self.send::<Pause>(Id { id: info.id });
        } else {
            self.send::<Resume>(Id { id: info.id });
        }
    }

    pub fn open_add_dialog(&self, links: Vec<String>) {
        let imp = self.imp();
        if let Some(dialog) = imp.add_dialog.upgrade().filter(|dialog| dialog.parent().is_some()) {
            dialog.add_links(&links);
            return;
        }
        let settings = imp.settings.borrow().clone();
        let Some(settings) = settings.filter(|_| imp.connection.get() == Connection::Connected) else {
            imp.waiting_links.replace(Some(links));
            return;
        };
        let dialog = AddDialog::new(self, self.engine(), &settings, &links);
        imp.add_dialog.set(Some(&dialog));
        dialog.present(Some(self));
    }

    fn paste(&self) {
        if self.visible_dialog().is_some() {
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let text = window.clipboard().read_text_future().await.ok().flatten().unwrap_or_default();
                window.offer(links::find(&text), "There is no web link in the clipboard");
            }
        ));
    }

    fn offer(&self, links: Vec<String>, otherwise: &str) -> bool {
        let any = !links.is_empty();
        if any {
            self.open_add_dialog(links);
        } else {
            self.show_message(otherwise);
        }
        any
    }

    fn open_preferences(&self) {
        let imp = self.imp();
        let Some(settings) = imp.settings.borrow().clone() else { return };
        let dialog = PreferencesDialog::new(self.engine(), &settings);
        imp.preferences.set(Some(&dialog));
        dialog.present(Some(self));
    }

    fn stop_engine(&self) {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                match window.engine().clone().shut_down().await {
                    Ok(()) => window.application().expect("set by new()").quit(),
                    Err(message) => window.show_message(&message),
                }
            }
        ));
    }

    fn cancel(&self, info: &DownloadInfo) {
        let id = info.id;
        let run = move |window: &Self| window.send::<Cancel>(Id { id });
        if info.downloaded == 0 {
            return run(self);
        }
        self.confirm(
            "Cancel Download?",
            &format!("The part of “{}” downloaded so far will be deleted.", info.filename),
            ("_Keep", "_Cancel Download"),
            run,
        );
    }

    fn remove(&self, info: &DownloadInfo) {
        let id = info.id;
        let run = move |window: &Self| window.send::<RemoveDownload>(Remove { id, delete_file: false });
        if info.state.is_finished() && !has_partial_data(info) {
            return run(self);
        }
        self.confirm(
            "Remove Download?",
            &format!("“{}” is not finished. The part downloaded so far will be deleted.", info.filename),
            ("_Keep", "_Remove"),
            run,
        );
    }

    fn clear_finished(&self) {
        let run = |window: &Self| window.send::<ClearFinished>(Empty {});
        if !self.imp().downloads.any(has_partial_data) {
            return run(self);
        }
        self.confirm(
            "Clear Failed Downloads Too?",
            "Some failed downloads could still be continued. The parts downloaded so far will be deleted.",
            ("_Keep", "_Clear"),
            run,
        );
    }

    fn delete_file(&self, info: &DownloadInfo) {
        let id = info.id;
        self.confirm(
            "Delete File?",
            &format!(
                "“{}” will be permanently deleted from “{}”.",
                info.filename,
                crate::folder::display(&info.directory)
            ),
            ("_Keep", "_Delete"),
            move |window| window.send::<RemoveDownload>(Remove { id, delete_file: true }),
        );
    }

    fn confirm(
        &self,
        heading: &str,
        body: &str,
        (keep, go_on): (&str, &str),
        run: impl FnOnce(&Self) + 'static,
    ) {
        let dialog = adw::AlertDialog::new(Some(heading), Some(body));
        dialog.add_responses(&[("keep", keep), ("go-on", go_on)]);
        dialog.set_response_appearance("go-on", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("keep"));
        dialog.set_close_response("keep");
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if dialog.choose_future(Some(&window)).await == "go-on" {
                    run(&window);
                }
            }
        ));
    }

    fn limit_speed(&self, info: &DownloadInfo) {
        let id = info.id;
        let speed = SpeedLimit::new("");
        speed.set(info.speed_limit);
        let rows = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        rows.append(&speed.toggle);
        rows.append(&speed.value);

        let dialog = adw::AlertDialog::new(Some("Speed Limit"), Some(&info.filename));
        dialog.set_extra_child(Some(&rows));
        dialog.add_responses(&[("cancel", "_Cancel"), ("apply", "_Apply")]);
        dialog.set_response_appearance("apply", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("apply"));
        dialog.set_close_response("cancel");
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if dialog.choose_future(Some(&window)).await == "apply" {
                    speed.commit();
                    window.send::<SetSpeedLimit>(SpeedLimitParams { id, speed_limit: speed.get() });
                }
            }
        ));
    }

    fn open_file(&self, info: &DownloadInfo) {
        let (file, name) = (gio::File::for_path(info.path()), info.filename.clone());
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if exists(&file).await {
                    let opened = gtk::FileLauncher::new(Some(&file)).launch_future(Some(&window)).await;
                    window.report_launch(&name, opened);
                } else {
                    window.show_message(&format!("“{name}” has been moved or deleted"));
                }
            }
        ));
    }

    /// Selects the file in the file manager. Opens just the folder if the file is gone
    /// or there is no file manager that can select files.
    fn show_in_folder(&self, info: &DownloadInfo) {
        let (file, folder) = (gio::File::for_path(info.path()), gio::File::for_path(&info.directory));
        let folder_name = crate::folder::display(&info.directory);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let selected = exists(&file).await
                    && gtk::FileLauncher::new(Some(&file))
                        .open_containing_folder_future(Some(&window))
                        .await
                        .is_ok();
                if !selected {
                    let opened = gtk::FileLauncher::new(Some(&folder)).launch_future(Some(&window)).await;
                    window.report_launch(&folder_name, opened);
                }
            }
        ));
    }

    fn report_launch(&self, name: &str, result: Result<(), glib::Error>) {
        if let Err(mut error) = result
            && !error.matches(gtk::DialogError::Dismissed)
        {
            gio::DBusError::strip_remote_error(&mut error);
            self.show_message(&format!("Cannot open “{name}”: {}", error.message()));
        }
    }
}

/// A failed download counts as finished, but retrying it continues where it stopped.
fn has_partial_data(info: &DownloadInfo) -> bool {
    info.state == DownloadState::Failed && info.downloaded > 0
}

async fn exists(file: &gio::File) -> bool {
    let query = file.query_info_future(
        gio::FILE_ATTRIBUTE_STANDARD_TYPE,
        gio::FileQueryInfoFlags::NONE,
        glib::Priority::DEFAULT,
    );
    query.await.is_ok()
}

fn shortcuts(scope: gtk::ShortcutScope, entries: &[(&str, &str)]) -> gtk::ShortcutController {
    let controller = gtk::ShortcutController::new();
    controller.set_scope(scope);
    for (trigger, action) in entries {
        controller.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(trigger),
            Some(gtk::NamedAction::new(action)),
        ));
    }
    controller
}

fn main_menu() -> gio::Menu {
    let menu = gio::Menu::new();
    for entries in [
        &[
            ("Pause All", "win.pause-all"),
            ("Resume All", "win.resume-all"),
            ("Clear Finished", "win.clear-finished"),
        ][..],
        &[
            ("Preferences", "win.preferences"),
            ("Keyboard Shortcuts", "win.shortcuts"),
            ("About Libre Download Manager", "win.about"),
        ],
        &[("Quit and Stop Downloads", "win.stop-engine")],
    ] {
        let section = gio::Menu::new();
        for (label, action) in entries {
            section.append(Some(label), Some(action));
        }
        menu.append_section(None, &section);
    }
    menu
}

fn shortcuts_dialog() -> adw::ShortcutsDialog {
    let dialog = adw::ShortcutsDialog::new();
    for (title, items) in [
        (
            "Downloads",
            &[
                ("Add Download", "<Control>n"),
                ("Add the Link in the Clipboard", "<Control>v"),
                ("Search", "<Control>f"),
            ][..],
        ),
        (
            "Selected Download",
            &[
                ("Open, Pause or Resume", "Return"),
                ("Remove From List", "Delete"),
                ("Show More Actions", "<Shift>F10"),
            ],
        ),
        (
            "General",
            &[
                ("Main Menu", "F10"),
                ("Preferences", "<Control>comma"),
                ("Keyboard Shortcuts", "<Control>question"),
                ("Close Window, Downloads Continue", "<Control>w <Control>q"),
            ],
        ),
    ] {
        let section = adw::ShortcutsSection::new(Some(title));
        for (title, accelerator) in items {
            section.add(adw::ShortcutsItem::new(title, accelerator));
        }
        dialog.add(section);
    }
    dialog
}

fn about_dialog() -> adw::AboutDialog {
    adw::AboutDialog::builder()
        .application_name("Libre Download Manager")
        .application_icon(APP_ID)
        .developer_name("habibium")
        .version(env!("CARGO_PKG_VERSION"))
        .website("https://github.com/habibium/libre-download-manager")
        .issue_url("https://github.com/habibium/libre-download-manager/issues")
        .license_type(gtk::License::Gpl30)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_download_is_either_active_or_finished() {
        use DownloadState::*;
        for state in [Queued, Connecting, Downloading, Retrying, Paused, Completed, Failed, Cancelled] {
            assert!(Filter::All.accepts(state));
            assert_ne!(Filter::Active.accepts(state), Filter::Finished.accepts(state));
        }
    }
}
