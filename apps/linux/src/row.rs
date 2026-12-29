//! One download in the list. Rows are recycled, so everything is set in `bind`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, pango};
use ldm_ipc::types::{DownloadInfo, DownloadState, Kind, Priority};

use crate::advice;
use crate::menus;
use crate::model::Download;
use crate::widgets::{set_running, set_text, unbreakable, without_hyphens};

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::DownloadRow)]
    pub struct DownloadRow {
        /// Shows a check box instead of the buttons.
        #[property(get, set = Self::set_selecting)]
        pub selecting: Cell<bool>,

        pub check: gtk::CheckButton,
        pub icon: gtk::Image,
        pub name: gtk::Label,
        pub priority: gtk::Image,
        pub verified: gtk::Image,
        pub progress: gtk::ProgressBar,
        pub summary: gtk::Label,
        pub buttons: gtk::Box,
        pub main_button: gtk::Button,
        pub menu_button: gtk::MenuButton,
        pub context_menu: RefCell<Option<gtk::PopoverMenu>>,
        pub list_item: glib::WeakRef<gtk::ListItem>,
        pub bound: RefCell<Option<(Download, glib::SignalHandlerId)>>,
        pub shown: RefCell<Option<Look>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DownloadRow {
        const NAME: &'static str = "LdmDownloadRow";
        type Type = super::DownloadRow;
        type ParentType = gtk::Box;
    }

    #[glib::derived_properties]
    impl ObjectImpl for DownloadRow {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().build();
        }

        fn dispose(&self) {
            self.obj().close_context_menu();
        }
    }

    impl WidgetImpl for DownloadRow {}
    impl BoxImpl for DownloadRow {}

    impl DownloadRow {
        fn set_selecting(&self, selecting: bool) {
            self.selecting.set(selecting);
            self.check.set_visible(selecting);
            self.buttons.set_visible(!selecting);
            self.obj().set_margin_end(if selecting { 12 } else { 0 });
        }
    }
}

/// While a download waits for its new link.
pub const CLICK_AGAIN: &str = "Click the download in the browser";

/// Everything but the progress.
#[derive(PartialEq)]
pub struct Look {
    name: String,
    state: DownloadState,
    status: String,
    priority: Priority,
    is_verified: bool,
    has_expired: bool,
    /// There is a file, but something went wrong afterwards.
    has_warning: bool,
    /// Decides about the button.
    start_at: Option<u64>,
}

impl Look {
    fn of(info: &DownloadInfo) -> Self {
        Self {
            name: info.filename.clone(),
            state: info.state,
            status: if info.awaits_link { CLICK_AGAIN.into() } else { advice::plain(&info.text.status) },
            priority: info.priority,
            is_verified: info.verified,
            has_expired: info.needs_new_link,
            has_warning: info.state.has_file() && info.error.is_some(),
            start_at: info.start_at,
        }
    }

    fn spoken(&self) -> String {
        let mut parts = vec![self.status.as_str()];
        match self.priority {
            Priority::High => parts.push("high priority"),
            Priority::Normal => {}
            Priority::Low => parts.push("low priority"),
        }
        if self.is_verified {
            parts.push("verified");
        }
        parts.join(", ")
    }
}

glib::wrapper! {
    pub struct DownloadRow(ObjectSubclass<imp::DownloadRow>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for DownloadRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl DownloadRow {
    fn build(&self) {
        let imp = self.imp();
        self.set_spacing(12);
        self.add_css_class("download");

        // The whole row is the target.
        imp.check.set_can_target(false);
        imp.check.set_can_focus(false);
        imp.check.set_visible(false);
        imp.check.set_valign(gtk::Align::Center);
        imp.check.set_accessible_role(gtk::AccessibleRole::Presentation);

        imp.icon.set_pixel_size(24);
        imp.icon.set_accessible_role(gtk::AccessibleRole::Presentation);

        imp.name.set_xalign(0.0);
        imp.name.set_ellipsize(pango::EllipsizeMode::Middle);
        imp.name.set_has_tooltip(true);
        imp.name.connect_query_tooltip(|name, _, _, _, tooltip| {
            tooltip.set_text(Some(&name.text()));
            name.layout().is_ellipsized()
        });
        imp.priority.add_css_class("dimmed");
        imp.verified.set_icon_name(Some("verified-symbolic"));
        imp.verified.set_tooltip_text(Some("Verified"));
        imp.verified.add_css_class("dimmed");
        let title = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        title.append(&imp.name);
        title.append(&imp.priority);
        title.append(&imp.verified);

        imp.progress.update_property(&[gtk::accessible::Property::Label("Progress")]);

        imp.summary.set_xalign(0.0);
        imp.summary.set_wrap(true);
        imp.summary.set_wrap_mode(pango::WrapMode::WordChar);
        imp.summary.set_lines(3);
        without_hyphens(&imp.summary);
        imp.summary.set_ellipsize(pango::EllipsizeMode::End);
        imp.summary.set_css_classes(&["caption", "numeric"]);

        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        text.append(&title);
        text.append(&imp.progress);
        text.append(&imp.summary);

        imp.main_button.set_valign(gtk::Align::Center);
        imp.main_button.add_css_class("flat");

        imp.menu_button.set_icon_name("view-more-symbolic");
        imp.menu_button.set_tooltip_text(Some("More Actions"));
        imp.menu_button.set_valign(gtk::Align::Center);
        imp.menu_button.add_css_class("flat");
        imp.menu_button.set_create_popup_func(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |button| button.set_menu_model(row.menu().as_ref())
        ));

        imp.buttons.append(&imp.main_button);
        imp.buttons.append(&imp.menu_button);

        self.append(&imp.check);
        self.append(&imp.icon);
        self.append(&text);
        self.append(&imp.buttons);

        let secondary = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        secondary.connect_pressed(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |click, _, x, y| {
                click.set_state(gtk::EventSequenceState::Claimed);
                row.open_context_menu(Some((x, y)));
            }
        ));
        self.add_controller(secondary);

        let primary = gtk::GestureClick::builder().button(gdk::BUTTON_PRIMARY).build();
        primary.connect_released(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |click, _, _, _| {
                let several = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
                if !click.current_event_state().intersects(several) && !row.selecting() {
                    row.activate_download("win.details");
                }
            }
        ));
        self.add_controller(primary);

        // While selecting, a click adds or removes this one and leaves the others alone.
        let toggle = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        toggle.connect_pressed(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |click, _, _, _| {
                let extends = click.current_event_state().contains(gdk::ModifierType::SHIFT_MASK);
                if row.selecting() && !extends {
                    click.set_state(gtk::EventSequenceState::Claimed);
                    row.toggle();
                }
            }
        ));
        self.add_controller(toggle);

        let hold = gtk::GestureLongPress::builder().touch_only(true).build();
        hold.connect_pressed(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |hold, _, _| {
                if !row.selecting() {
                    hold.set_state(gtk::EventSequenceState::Claimed);
                    let _ = row.activate_action("win.select", None);
                    row.toggle();
                }
            }
        ));
        self.add_controller(hold);
    }

    fn toggle(&self) {
        if let Some(item) = self.imp().list_item.upgrade() {
            let _ =
                self.activate_action("list.select-item", Some(&(item.position(), true, false).to_variant()));
        }
    }

    pub fn activate_download(&self, action: &str) {
        if let Some(info) = self.info() {
            let _ = self.activate_action(action, Some(&info.id.to_variant()));
        }
    }

    pub fn bind(&self, download: &Download, list_item: &gtk::ListItem) {
        self.unbind();
        self.imp().list_item.set(Some(list_item));
        let handler = download.connect_changed(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |download| row.show(&download.info())
        ));
        self.imp().bound.replace(Some((download.clone(), handler)));
        self.show(&download.info());
    }

    pub fn unbind(&self) {
        if let Some((download, handler)) = self.imp().bound.take() {
            download.disconnect(handler);
        }
        self.imp().shown.take();
        self.close_context_menu();
        self.imp().menu_button.popdown();
    }

    pub fn follow_selection(&self, list_item: &gtk::ListItem) {
        list_item.bind_property("selected", &self.imp().check, "active").sync_create().build();
    }

    pub fn info(&self) -> Option<Rc<DownloadInfo>> {
        self.imp().bound.borrow().as_ref().map(|(download, _)| download.info())
    }

    fn show(&self, info: &DownloadInfo) {
        let imp = self.imp();
        let look = Look::of(info);
        if imp.shown.borrow().as_ref() != Some(&look) {
            self.show_look(info, &look);
            imp.shown.replace(Some(look));
        }
        let summary = if info.awaits_link { CLICK_AGAIN } else { info.text.summary.as_str() };
        set_text(&imp.summary, &unbreakable(&advice::plain(summary)));
        // No bar for an unknown length: a pulsing one redraws at the full frame rate and
        // says less than the size and speed below it.
        let is_over = info.state.is_finished() || info.state.has_file();
        let fraction = info.fraction().filter(|_| !is_over);
        imp.progress.set_visible(fraction.is_some());
        // GTK redraws even when the fraction stays the same.
        if let Some(fraction) = fraction.filter(|&fraction| fraction != imp.progress.fraction()) {
            imp.progress.set_fraction(fraction);
        }
    }

    fn show_look(&self, info: &DownloadInfo, look: &Look) {
        let imp = self.imp();
        if imp.name.text() != info.filename {
            imp.name.set_text(&info.filename);
        }
        imp.icon.set_from_gicon(&file_icon(info));
        if let Some(list_item) = imp.list_item.upgrade() {
            list_item.set_accessible_label(&info.filename);
            list_item.set_accessible_description(&look.spoken());
        }
        set_running(&imp.progress, info.state.is_active());
        show_priority(&imp.priority, info.priority);
        imp.verified.set_visible(info.verified);

        let failed = info.state == DownloadState::Failed && !info.awaits_link;
        let is_quiet = !failed && !look.has_warning;
        for (class, active) in [("error", failed), ("warning", look.has_warning), ("dimmed", is_quiet)] {
            if active {
                imp.summary.add_css_class(class);
            } else {
                imp.summary.remove_css_class(class);
            }
        }

        let main = menus::main_action(info);
        imp.main_button.set_icon_name(main.icon);
        imp.main_button.set_tooltip_text(Some(main.label.trim_end_matches('…')));
        imp.main_button.update_property(&[gtk::accessible::Property::Label(main.label)]);
        imp.main_button.set_action_target_value(Some(&info.id.to_variant()));
        imp.main_button.set_action_name(Some(main.action));

        // An open menu must not offer what is no longer possible.
        for popover in
            [imp.menu_button.popover(), imp.context_menu.borrow().clone().and_upcast()].into_iter().flatten()
        {
            if let Some(menu) = popover.downcast_ref::<gtk::PopoverMenu>().filter(|menu| menu.is_visible()) {
                menu.set_menu_model(Some(&menus::for_download(self, info)));
            }
        }
    }

    fn menu(&self) -> Option<gio::MenuModel> {
        self.info().map(|info| menus::for_download(self, &info).upcast())
    }

    /// Without a position the menu belongs to the whole row, as after a key press.
    pub fn open_context_menu(&self, position: Option<(f64, f64)>) {
        self.close_context_menu();
        let popover = gtk::PopoverMenu::from_model(self.menu().as_ref());
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        let (x, y) = position.unwrap_or((0.0, self.height() as f64));
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.set_parent(self);
        popover.connect_closed(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |popover| {
                // The chosen action only runs after this signal.
                let popover = popover.clone();
                glib::idle_add_local_once(move || {
                    if row.imp().context_menu.borrow().as_ref() == Some(&popover) {
                        row.close_context_menu();
                    }
                });
            }
        ));
        popover.popup();
        self.imp().context_menu.replace(Some(popover));
    }

    fn close_context_menu(&self) {
        if let Some(popover) = self.imp().context_menu.take() {
            popover.unparent();
        }
    }
}

pub fn show_priority(image: &gtk::Image, priority: Priority) {
    let (icon, text) = match priority {
        Priority::High => ("priority-high-symbolic", "High priority"),
        Priority::Normal => return image.set_visible(false),
        Priority::Low => ("priority-low-symbolic", "Low priority"),
    };
    image.set_icon_name(Some(icon));
    image.set_tooltip_text(Some(text));
    image.update_property(&[gtk::accessible::Property::Label(text)]);
    image.set_visible(true);
}

pub fn file_icon(info: &DownloadInfo) -> gio::ThemedIcon {
    // A torrent often is a folder, whose name says nothing about a type.
    if info.kind == Kind::Torrent && !info.filename.contains('.') {
        return gio::ThemedIcon::new("folder-symbolic");
    }
    // The name of a video is only known after a while.
    if info.kind == Kind::Media && !info.filename.contains('.') {
        return gio::ThemedIcon::new("video-x-generic-symbolic");
    }
    icon_for(&info.filename)
}

/// Picks a symbolic icon by the ending of the name.
pub fn icon_for(filename: &str) -> gio::ThemedIcon {
    let (content_type, _) = gio::content_type_guess(Some(filename), None);
    let icon = gio::content_type_get_symbolic_icon(&content_type).downcast::<gio::ThemedIcon>();
    // The names end with full-colour fallbacks, which are out of place next to symbolic icons.
    let mut names: Vec<String> =
        icon.map(|icon| icon.names().iter().map(|name| name.to_string()).collect()).unwrap_or_default();
    names.retain(|name| name.ends_with("-symbolic"));
    names.push("text-x-generic-symbolic".into());
    gio::ThemedIcon::from_names(&names.iter().map(String::as_str).collect::<Vec<_>>())
}
