//! The main window: the list of downloads, and next to it or in its place the details of one of them or
//! the statistics.

mod actions;
mod categories;
mod changes;
mod clipboard;
mod files;
mod layout;
mod list;
mod messages;
mod pane;
mod plans;
mod removal;
mod selection;
mod space;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use async_channel::Receiver;
use gtk::{gio, glib};
use ldm_ipc::protocol::Method;
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, EngineStatus, Settings, Stats};

use crate::APP_ID;
use crate::add::AddDialog;
use crate::application::Application;
use crate::details::DetailsPage;
use crate::engine::{Engine, Message};
use crate::links::Offer;
use crate::memory::{Memory, WindowSize};
use crate::model::Downloads;
use crate::preferences::PreferencesDialog;
use crate::statistics::{Queue, StatisticsPage, TotalSpeed};
use layout::Room;
use list::Filter;
use messages::Connection;
use pane::Pane;
pub use plans::WHEN_DONE;
use removal::Removal;

const DEFAULT_SIZE: WindowSize = WindowSize { width: 1000, height: 680, is_maximized: false };

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::Window)]
    pub struct Window {
        /// Several downloads are being selected; rows have check boxes.
        #[property(get, set)]
        pub selecting: Cell<bool>,

        pub engine: OnceCell<Rc<Engine>>,
        pub memory: OnceCell<Memory>,
        pub downloads: Downloads,
        pub settings: RefCell<Option<Settings>>,
        pub status: RefCell<EngineStatus>,
        pub connection: Cell<Connection>,
        pub slow_start: Cell<bool>,
        /// Newest progress per download that is not drawn yet.
        pub progress: RefCell<HashMap<DownloadId, DownloadInfo>>,
        pub progress_scheduled: Cell<bool>,
        /// What to offer once the settings are known.
        pub waiting: RefCell<Option<Offer>>,
        /// Downloads that this app has added itself.
        pub own: RefCell<HashSet<DownloadId>>,
        pub add_dialog: glib::WeakRef<AddDialog>,
        pub preferences: glib::WeakRef<PreferencesDialog>,

        pub filter_choice: Cell<Filter>,
        /// Only this kind of file.
        pub category: RefCell<Option<String>>,
        pub search: RefCell<String>,
        pub filter: OnceCell<gtk::CustomFilter>,
        pub selection: OnceCell<gtk::MultiSelection>,
        pub to_reveal: Cell<Option<DownloadId>>,
        /// Gone from the list, but the engine does not know yet.
        pub removal: RefCell<Option<Removal>>,

        pub room: Cell<Room>,
        pub pane: Cell<Option<Pane>>,
        pub details: OnceCell<DetailsPage>,
        pub statistics: OnceCell<StatisticsPage>,
        pub stats: RefCell<Stats>,
        pub is_asking_for_stats: Cell<bool>,
        /// Not drawn yet.
        pub has_new_stats: Cell<bool>,
        pub space_checked: Cell<Option<std::time::Instant>>,

        pub toasts: adw::ToastOverlay,
        pub split: adw::NavigationSplitView,
        pub view: adw::ToolbarView,
        pub header: adw::HeaderBar,
        pub title: adw::WindowTitle,
        pub select_button: gtk::Button,
        pub search_button: gtk::ToggleButton,
        pub statistics_button: gtk::Button,
        pub menu_button: gtk::MenuButton,
        pub selection_header: adw::HeaderBar,
        pub selection_title: adw::WindowTitle,
        pub selection_bar: gtk::ActionBar,
        pub selection_labels: RefCell<Vec<adw::ButtonContent>>,
        pub filter_bar: gtk::Box,
        pub filter_toggles: adw::ToggleGroup,
        pub category_button: gtk::MenuButton,
        pub category_icon: gtk::Image,
        pub category_label: gtk::Label,
        pub category_list: gtk::ListBox,
        pub search_bar: gtk::SearchBar,
        pub search_entry: gtk::SearchEntry,
        pub banner: OnceCell<adw::Banner>,
        pub plan_banner: OnceCell<adw::Banner>,
        pub space_banner: OnceCell<adw::Banner>,
        pub total: TotalSpeed,
        pub total_revealer: gtk::Revealer,
        pub pages: gtk::Stack,
        pub list: OnceCell<gtk::ListView>,
        pub failed_page: adw::StatusPage,
        pub retry_button: gtk::Button,
        pub no_match_page: adw::StatusPage,
        /// Links from the clipboard that are being offered.
        pub copied: RefCell<Vec<String>>,
        pub clipboard_bar: OnceCell<gtk::Widget>,
        pub clipboard_text: gtk::Label,
        /// Several downloads that appear at once are filtered together.
        pub refilter_scheduled: Cell<bool>,
        pub browser_hint: OnceCell<gtk::Widget>,
        pub browser_hint_on_empty_page: OnceCell<gtk::Widget>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Window {
        const NAME: &'static str = "LdmWindow";
        type Type = super::Window;
        type ParentType = adw::ApplicationWindow;
    }

    #[glib::derived_properties]
    impl ObjectImpl for Window {}
    impl WidgetImpl for Window {}
    impl WindowImpl for Window {
        fn close_request(&self) -> glib::Propagation {
            self.obj().remember();
            self.parent_close_request()
        }
    }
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
        let memory = Memory::open(engine.state_dir());
        let size = memory.window_size().unwrap_or(DEFAULT_SIZE);
        let window: Self = glib::Object::builder()
            .property("application", app)
            .property("title", "Libre Download Manager")
            .property("icon-name", APP_ID)
            .property("default-width", size.width)
            .property("default-height", size.height)
            .property("maximized", size.is_maximized)
            .property("width-request", 360)
            .property("height-request", 294)
            .build();
        let _ = window.imp().engine.set(engine);
        let _ = window.imp().memory.set(memory);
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

    /// Call before the app exits: nothing may be left that only the window knows.
    pub fn remember(&self) {
        self.commit_removal();
        let (width, height) = self.default_size();
        let size = WindowSize { width, height, is_maximized: self.is_maximized() };
        if width > 0 && height > 0 {
            self.memory().set_window_size(size);
        }
    }

    fn engine(&self) -> &Rc<Engine> {
        self.imp().engine.get().expect("set by new()")
    }

    fn memory(&self) -> &Memory {
        self.imp().memory.get().expect("set by new()")
    }

    fn list(&self) -> &gtk::ListView {
        self.imp().list.get().expect("set by build()")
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

    /// Shows what the engine has told, in everything but the rows, which follow by themselves.
    fn refresh(&self) {
        let imp = self.imp();
        let infos = self.visible_infos();
        let any = |test: fn(&DownloadInfo) -> bool| infos.iter().any(|info| test(info));
        let empty = infos.is_empty();
        let connection = imp.connection.get();

        let page = match connection {
            Connection::Starting if imp.slow_start.get() => "starting",
            Connection::Starting => "blank",
            Connection::Lost if empty => "failed",
            _ if empty => "empty",
            _ if self.selection().n_items() == 0 => "no-match",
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
            self.set_selecting(false);
        }
        imp.search_button.set_visible(!empty);
        imp.filter_bar.set_visible(!empty);
        self.show_category();
        self.place_buttons();
        self.show_plans();
        self.show_browser_hint(!empty);

        let connected = connection == Connection::Connected;
        self.enable("add", connected);
        self.enable("add-torrent", connected);
        self.enable("page-links", connected);
        self.enable("slow-mode", connected);
        self.enable("when-done", connected);
        self.enable("search", !empty);
        self.enable("select", !empty);
        self.enable("select-all", !empty);
        self.enable("preferences", imp.settings.borrow().is_some());
        self.enable("pause-all", any(|info| info.state.can_pause()));
        self.enable("resume-all", any(|info| info.state == DownloadState::Paused));
        self.enable("clear-finished", any(|info| info.state.is_finished()));
        self.show_selection();
        self.show_total();
        self.check_space();
    }

    /// All downloads but those that were just removed.
    fn visible_infos(&self) -> Vec<Rc<DownloadInfo>> {
        let removal = self.imp().removal.borrow();
        let is_removed = |id| removal.as_ref().is_some_and(|removal| removal.contains(id));
        self.imp().downloads.infos().filter(|info| !is_removed(info.id)).collect()
    }

    fn queue(&self) -> Queue {
        let infos = self.visible_infos();
        let speed_limit = self.limit_of_all();
        Queue { speed_limit, ..Queue::of(infos.iter().map(Rc::as_ref)) }
    }

    /// Bytes per second for everything together, or `0`.
    fn limit_of_all(&self) -> u64 {
        let is_slow = self.imp().status.borrow().is_slow;
        let limit = |settings: &Settings| if is_slow { settings.slow_limit } else { settings.speed_limit };
        self.imp().settings.borrow().as_ref().map_or(0, limit)
    }

    fn enable(&self, action: &str, enabled: bool) {
        let action = self.lookup_action(action).and_downcast::<gio::SimpleAction>();
        action.expect("registered in set_up_actions()").set_enabled(enabled);
    }

    pub fn show_message(&self, message: &str) {
        self.imp().toasts.add_toast(adw::Toast::builder().title(message).use_markup(false).build());
    }
}
