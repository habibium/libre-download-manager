//! One download in the list. Rows are recycled, so everything is set in `bind`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, pango};
use ldm_ipc::types::{DownloadInfo, DownloadState};

use crate::model::Download;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct DownloadRow {
        pub icon: gtk::Image,
        pub name: gtk::Label,
        pub progress: gtk::ProgressBar,
        pub summary: gtk::Label,
        pub main_button: gtk::Button,
        pub menu_button: gtk::MenuButton,
        pub context_menu: RefCell<Option<gtk::PopoverMenu>>,
        pub list_item: glib::WeakRef<gtk::ListItem>,
        pub bound: RefCell<Option<(Download, glib::SignalHandlerId)>>,
        pub shown_state: Cell<Option<DownloadState>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DownloadRow {
        const NAME: &'static str = "LdmDownloadRow";
        type Type = super::DownloadRow;
        type ParentType = gtk::Box;
    }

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
        self.set_margin_top(9);
        self.set_margin_bottom(9);
        self.set_margin_start(6);

        imp.icon.set_pixel_size(24);
        imp.icon.set_accessible_role(gtk::AccessibleRole::Presentation);

        imp.name.set_xalign(0.0);
        imp.name.set_ellipsize(pango::EllipsizeMode::Middle);
        imp.name.set_has_tooltip(true);
        imp.name.connect_query_tooltip(|name, _, _, _, tooltip| {
            tooltip.set_text(Some(&name.text()));
            name.layout().is_ellipsized()
        });

        imp.progress.update_property(&[gtk::accessible::Property::Label("Progress")]);

        imp.summary.set_xalign(0.0);
        imp.summary.set_wrap(true);
        imp.summary.set_wrap_mode(pango::WrapMode::WordChar);
        imp.summary.set_lines(3);
        imp.summary.set_ellipsize(pango::EllipsizeMode::End);
        imp.summary.set_css_classes(&["caption", "numeric"]);

        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        text.append(&imp.name);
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

        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        buttons.append(&imp.main_button);
        buttons.append(&imp.menu_button);

        self.append(&imp.icon);
        self.append(&text);
        self.append(&buttons);

        let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = row)]
            self,
            move |click, _, x, y| {
                click.set_state(gtk::EventSequenceState::Claimed);
                row.open_context_menu(Some((x, y)));
            }
        ));
        self.add_controller(click);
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
        self.imp().shown_state.set(None);
        self.close_context_menu();
        self.imp().menu_button.popdown();
    }

    pub fn info(&self) -> Option<Rc<DownloadInfo>> {
        self.imp().bound.borrow().as_ref().map(|(download, _)| download.info())
    }

    fn show(&self, info: &DownloadInfo) {
        let imp = self.imp();
        let state_changed = imp.shown_state.replace(Some(info.state)) != Some(info.state);
        if state_changed || imp.name.text() != info.filename {
            imp.name.set_text(&info.filename);
            imp.icon.set_from_gicon(&file_icon(&info.filename));
            if let Some(list_item) = imp.list_item.upgrade() {
                list_item.set_accessible_label(&info.filename);
                list_item.set_accessible_description(&info.text.status);
            }
        }
        imp.summary.set_text(&info.text.summary);
        if state_changed {
            self.show_state(info);
        }
        // No bar for an unknown length: a pulsing one redraws at the full frame rate and
        // says less than the size and speed below it.
        let fraction = info.fraction().filter(|_| !info.state.is_finished());
        imp.progress.set_visible(fraction.is_some());
        // GTK redraws even when the fraction stays the same.
        if let Some(fraction) = fraction.filter(|&fraction| fraction != imp.progress.fraction()) {
            imp.progress.set_fraction(fraction);
        }
    }

    fn show_state(&self, info: &DownloadInfo) {
        let imp = self.imp();
        let failed = info.state == DownloadState::Failed;
        for (class, active) in [("error", failed), ("dimmed", !failed)] {
            if active {
                imp.summary.add_css_class(class);
            } else {
                imp.summary.remove_css_class(class);
            }
        }

        let (icon, label, action) = main_action(info.state);
        imp.main_button.set_icon_name(icon);
        imp.main_button.set_tooltip_text(Some(label));
        imp.main_button.update_property(&[gtk::accessible::Property::Label(label)]);
        imp.main_button.set_action_target_value(Some(&info.id.to_variant()));
        imp.main_button.set_action_name(Some(action));

        // An open menu must not offer what is no longer possible.
        for popover in
            [imp.menu_button.popover(), imp.context_menu.borrow().clone().and_upcast()].into_iter().flatten()
        {
            if let Some(menu) = popover.downcast_ref::<gtk::PopoverMenu>().filter(|menu| menu.is_visible()) {
                menu.set_menu_model(Some(&menu_for(info)));
            }
        }
    }

    fn menu(&self) -> Option<gio::MenuModel> {
        self.info().map(|info| menu_for(&info).upcast())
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

fn file_icon(filename: &str) -> gio::ThemedIcon {
    let (content_type, _) = gio::content_type_guess(Some(filename), None);
    let icon = gio::content_type_get_symbolic_icon(&content_type).downcast::<gio::ThemedIcon>();
    // The names end with full-colour fallbacks, which are out of place next to symbolic icons.
    let mut names: Vec<String> =
        icon.map(|icon| icon.names().iter().map(|name| name.to_string()).collect()).unwrap_or_default();
    names.retain(|name| name.ends_with("-symbolic"));
    names.push("text-x-generic-symbolic".into());
    gio::ThemedIcon::from_names(&names.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Icon, label and action of the button that is always in reach.
fn main_action(state: DownloadState) -> (&'static str, &'static str, &'static str) {
    match state {
        DownloadState::Completed => ("folder-open-symbolic", "Show in Folder", "win.show-in-folder"),
        DownloadState::Paused => ("media-playback-start-symbolic", "Resume", "win.resume"),
        DownloadState::Failed => ("view-refresh-symbolic", "Retry", "win.resume"),
        DownloadState::Cancelled => ("view-refresh-symbolic", "Download Again", "win.resume"),
        _ => ("media-playback-pause-symbolic", "Pause", "win.pause"),
    }
}

fn menu_for(info: &DownloadInfo) -> gio::Menu {
    let state = info.state;
    let menu = gio::Menu::new();
    let section = |entries: &[(bool, &str, &str)]| {
        let section = gio::Menu::new();
        for (_, label, action) in entries.iter().filter(|(shown, ..)| *shown) {
            let item = gio::MenuItem::new(Some(label), None);
            item.set_action_and_target_value(Some(action), Some(&info.id.to_variant()));
            section.append_item(&item);
        }
        menu.append_section(None, &section);
    };

    let completed = state == DownloadState::Completed;
    let (_, resume, _) = main_action(state);
    section(&[
        (completed, "Open", "win.open"),
        (completed, "Show in Folder", "win.show-in-folder"),
        (state.can_pause(), "Pause", "win.pause"),
        (state.can_resume(), resume, "win.resume"),
        (!state.is_finished(), "Limit Speed…", "win.limit-speed"),
    ]);
    section(&[(true, "Copy Link", "win.copy-link")]);
    section(&[
        (state.can_cancel(), "Cancel", "win.cancel"),
        (true, "Remove From List", "win.remove"),
        (completed, "Delete File", "win.delete-file"),
    ]);
    menu
}
