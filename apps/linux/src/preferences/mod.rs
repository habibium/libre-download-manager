//! All settings, in the groups of the design guide. What is changed counts at once.

mod addresses;
mod categories;
mod downloads;
mod general;
mod hours;
mod network;
mod proxy;
mod search;
mod speed;
mod torrents;
mod videos;

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::UpdateSettings;
use ldm_ipc::types::{Settings, SettingsPatch};

use crate::engine::Engine;
use crate::memory::Memory;
use crate::speed::SpeedLimit;
use crate::widgets::spin_row;

/// Turns a series of clicks on + into one update.
const SETTLE: Duration = Duration::from_millis(250);
/// Too narrow for the groups next to their rows.
const NARROW: &str = "max-width: 640sp";

type Loader = Box<dyn Fn(&Settings)>;

struct Group {
    name: &'static str,
    title: &'static str,
    /// What to find there.
    subtitle: &'static str,
    icon: &'static str,
    build: fn(&PreferencesDialog) -> adw::PreferencesPage,
}

const GROUPS: [Group; 6] = [
    Group {
        name: "general",
        title: "General",
        subtitle: "Folder, categories, start",
        icon: "emblem-system-symbolic",
        build: general::page,
    },
    Group {
        name: "downloads",
        title: "Downloads",
        subtitle: "Queue, connections, unpacking",
        icon: "folder-download-symbolic",
        build: downloads::page,
    },
    Group {
        name: "speed",
        title: "Speed and Times",
        subtitle: "Limits, slow mode, hours",
        icon: "alarm-symbolic",
        build: speed::page,
    },
    Group {
        name: "videos",
        title: "Videos",
        subtitle: "Quality, subtitles, programs",
        icon: "video-x-generic-symbolic",
        build: videos::page,
    },
    Group {
        name: "network",
        title: "Network",
        subtitle: "Proxy, logins, mirrors",
        icon: "network-server-symbolic",
        build: network::page,
    },
    Group {
        name: "torrents",
        title: "Torrents",
        subtitle: "Sending, trackers, port",
        icon: "network-workgroup-symbolic",
        build: torrents::page,
    },
];

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PreferencesDialog {
        pub engine: OnceCell<Rc<Engine>>,
        pub memory: OnceCell<Memory>,
        /// What the engine uses, as far as we know.
        pub saved: RefCell<Settings>,
        /// Chosen here but not sent yet.
        pub unsent: RefCell<SettingsPatch>,
        pub timer: RefCell<Option<glib::SourceId>>,
        pub requests: Cell<u32>,
        /// Set while the rows are filled in, so that this does not count as input.
        pub loading: Cell<bool>,
        /// Each shows its part of the settings.
        pub loaders: RefCell<Vec<Loader>>,
        /// Each accepts text that was typed but not confirmed.
        pub commits: RefCell<Vec<Box<dyn Fn()>>>,

        /// Parts of the pages whose widgets must not keep them, or none of them would ever go away.
        pub kept: RefCell<Vec<Rc<dyn Any>>>,

        pub toasts: adw::ToastOverlay,
        pub split: adw::NavigationSplitView,
        pub sidebar: gtk::Stack,
        pub entry: gtk::SearchEntry,
        pub groups: gtk::ListBox,
        pub results: gtk::ListBox,
        pub pages: RefCell<Vec<adw::NavigationPage>>,
        pub index: OnceCell<Vec<search::Found>>,
        /// Group and row for each of the results.
        pub found: RefCell<Vec<(usize, adw::PreferencesRow)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreferencesDialog {
        const NAME: &'static str = "LdmPreferencesDialog";
        type Type = super::PreferencesDialog;
        type ParentType = adw::Dialog;
    }

    impl ObjectImpl for PreferencesDialog {}
    impl WidgetImpl for PreferencesDialog {}
    impl AdwDialogImpl for PreferencesDialog {
        fn closed(&self) {
            for commit in &*self.commits.borrow() {
                commit();
            }
            self.obj().send();
        }
    }
}

glib::wrapper! {
    pub struct PreferencesDialog(ObjectSubclass<imp::PreferencesDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PreferencesDialog {
    pub fn new(engine: &Rc<Engine>, memory: &Memory, settings: &Settings) -> Self {
        let dialog: Self = glib::Object::builder()
            .property("title", "Preferences")
            .property("content-width", 860)
            .property("content-height", 660)
            .property("width-request", 340)
            .property("height-request", 280)
            .build();
        let _ = dialog.imp().engine.set(engine.clone());
        let _ = dialog.imp().memory.set(memory.clone());
        dialog.build();
        dialog.settings_changed(settings);
        dialog
    }

    fn build(&self) {
        let imp = self.imp();
        let header = |page: &adw::PreferencesPage| {
            let view = adw::ToolbarView::builder().content(page).build();
            view.add_top_bar(&adw::HeaderBar::new());
            view
        };
        let pages = GROUPS.iter().map(|group| {
            let page = (group.build)(self);
            adw::NavigationPage::builder().title(group.title).tag(group.name).child(&header(&page)).build()
        });
        let pages = pages.collect();
        imp.pages.replace(pages);

        imp.split.set_sidebar(Some(&self.build_sidebar()));
        imp.split.set_min_sidebar_width(230.0);
        imp.split.set_max_sidebar_width(290.0);
        imp.split.set_sidebar_width_fraction(0.32);
        imp.toasts.set_child(Some(&imp.split));
        self.set_child(Some(&imp.toasts));

        let condition = adw::BreakpointCondition::parse(NARROW).expect("a valid condition");
        let breakpoint = adw::Breakpoint::new(condition);
        breakpoint.add_setter(&imp.split, "collapsed", Some(&true.to_value()));
        self.add_breakpoint(breakpoint);
        // On its own, the list of groups has nothing that is shown next to it.
        imp.split.connect_collapsed_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.mark_group()
        ));
    }

    /// Shows one of [`GROUPS`]. Where there is little room, it takes the place of their list.
    pub fn open(&self, name: &str) {
        if let Some(index) = GROUPS.iter().position(|group| group.name == name) {
            self.show_group(index);
            // The first one is only where the list begins.
            self.imp().split.set_show_content(index > 0);
        }
    }

    fn show_group(&self, index: usize) {
        let page = self.imp().pages.borrow()[index].clone();
        if self.imp().split.content().as_ref() != Some(&page) {
            self.imp().split.set_content(Some(&page));
        }
        self.mark_group();
    }

    fn mark_group(&self) {
        let imp = self.imp();
        let is_mode =
            if imp.split.is_collapsed() { gtk::SelectionMode::None } else { gtk::SelectionMode::Single };
        imp.groups.set_selection_mode(is_mode);
        let shown = imp.split.content();
        let index = imp.pages.borrow().iter().position(|page| Some(page) == shown.as_ref());
        let row = index.and_then(|index| imp.groups.row_at_index(index as i32));
        imp.groups.select_row(row.as_ref());
    }

    fn engine(&self) -> &Rc<Engine> {
        self.imp().engine.get().expect("set by new()")
    }

    fn memory(&self) -> &Memory {
        self.imp().memory.get().expect("set by new()")
    }

    // Rows

    /// `show` is called with the settings at first and after every change.
    fn on_load(&self, show: impl Fn(&Settings) + 'static) {
        self.imp().loaders.borrow_mut().push(Box::new(show));
    }

    /// The same for what somebody types: only if it was changed elsewhere, so that a change of something else does
    /// not take away what is not confirmed yet.
    fn on_other_value<T: PartialEq + 'static>(
        &self,
        get: impl Fn(&Settings) -> T + 'static,
        show: impl Fn(&T) + 'static,
    ) {
        let last = RefCell::new(None);
        self.on_load(move |settings| {
            let value = get(settings);
            if last.borrow().as_ref() != Some(&value) {
                show(&value);
                last.replace(Some(value));
            }
        });
    }

    fn keep(&self, part: Rc<impl Any>) {
        self.imp().kept.borrow_mut().push(part);
    }

    fn on_close(&self, commit: impl Fn() + 'static) {
        self.imp().commits.borrow_mut().push(Box::new(commit));
    }

    fn switch(
        &self,
        title: &str,
        subtitle: &str,
        get: fn(&Settings) -> bool,
        set: fn(&mut SettingsPatch, bool),
    ) -> adw::SwitchRow {
        self.switch_with(title, subtitle, get, move |dialog, is_on| dialog.change(|patch| set(patch, is_on)))
    }

    fn switch_with(
        &self,
        title: &str,
        subtitle: &str,
        get: fn(&Settings) -> bool,
        changed: impl Fn(&Self, bool) + 'static,
    ) -> adw::SwitchRow {
        let row = adw::SwitchRow::builder().title(title).subtitle(subtitle).build();
        row.connect_active_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| changed(&dialog, row.is_active())
        ));
        self.on_load(glib::clone!(
            #[weak]
            row,
            move |settings| row.set_active(get(settings))
        ));
        row
    }

    fn number(
        &self,
        title: &str,
        subtitle: &str,
        range: RangeInclusive<u32>,
        get: fn(&Settings) -> u32,
        set: fn(&mut SettingsPatch, u32),
    ) -> adw::SpinRow {
        let (start, end) = (f64::from(*range.start()), f64::from(*range.end()));
        let row = spin_row(title, &gtk::Adjustment::new(start, start, end, 1.0, 10.0, 0.0));
        row.set_subtitle(subtitle);
        row.connect_value_notify(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| dialog.change(|patch| set(patch, row.value() as u32))
        ));
        self.on_load(glib::clone!(
            #[weak]
            row,
            move |settings| row.set_value(get(settings).into())
        ));
        self.on_close(glib::clone!(
            #[weak]
            row,
            move || row.update()
        ));
        row
    }

    fn speed_limit(
        &self,
        title: &str,
        subtitle: &str,
        get: fn(&Settings) -> u64,
        set: fn(&mut SettingsPatch, u64),
    ) -> SpeedLimit {
        let speed = SpeedLimit::new(title, subtitle);
        speed.connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |speed| {
                let limit = speed.get();
                dialog.change(|patch| set(patch, limit));
            }
        ));
        self.on_load({
            let speed = speed.clone();
            move |settings| speed.set(get(settings))
        });
        self.on_close({
            let speed = speed.clone();
            move || speed.commit()
        });
        speed
    }

    // Changes

    fn change(&self, edit: impl FnOnce(&mut SettingsPatch)) {
        let imp = self.imp();
        if imp.loading.get() {
            return;
        }
        edit(&mut imp.unsent.borrow_mut());
        if let Some(timer) = imp.timer.take() {
            timer.remove();
        }
        let timer = glib::timeout_add_local_once(
            SETTLE,
            glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move || {
                    dialog.imp().timer.take();
                    dialog.send();
                }
            ),
        );
        imp.timer.replace(Some(timer));
    }

    /// For settings that hold several values and are sent as a whole.
    fn change_part<T: Clone>(
        &self,
        part: fn(&mut SettingsPatch) -> &mut Option<T>,
        saved: fn(&Settings) -> &T,
        edit: impl FnOnce(&mut T),
    ) {
        let saved = saved(&self.imp().saved.borrow()).clone();
        self.change(|patch| edit(part(patch).get_or_insert(saved)));
    }

    fn send(&self) {
        let imp = self.imp();
        if let Some(timer) = imp.timer.take() {
            timer.remove();
        }
        let patch = imp.unsent.take();
        if patch == SettingsPatch::default() {
            return;
        }
        imp.requests.set(imp.requests.get() + 1);
        let engine = self.engine().clone();
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = dialog)]
            self,
            async move {
                let result = engine.call::<UpdateSettings>(patch).await;
                let imp = dialog.imp();
                imp.requests.set(imp.requests.get() - 1);
                match result {
                    Ok(settings) => dialog.settings_changed(&settings),
                    Err(message) => {
                        dialog.show_error(&message);
                        let saved = imp.saved.borrow().clone();
                        dialog.settings_changed(&saved);
                    }
                }
            }
        ));
    }

    /// Follows changes made elsewhere, but never while the user's own changes
    /// are on their way: the older value would jump back into the rows.
    pub fn settings_changed(&self, settings: &Settings) {
        let imp = self.imp();
        imp.saved.replace(settings.clone());
        if imp.requests.get() > 0 || imp.timer.borrow().is_some() {
            return;
        }
        imp.loading.set(true);
        for load in &*imp.loaders.borrow() {
            load(settings);
        }
        imp.loading.set(false);
    }

    fn show_error(&self, message: &str) {
        self.imp().toasts.add_toast(adw::Toast::builder().title(message).use_markup(false).build());
    }
}

fn group(title: &str, description: &str, rows: &[&gtk::Widget]) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(title).description(description).build();
    for row in rows {
        group.add(*row);
    }
    group
}

fn page(groups: &[&adw::PreferencesGroup]) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    for group in groups {
        page.add(*group);
    }
    page
}
