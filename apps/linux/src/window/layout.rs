//! What is where, from a phone to a very wide screen.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, glib};

use super::Window;
use crate::menus;
use crate::ticker::every_second;
use crate::widgets::{shortcuts, without_hyphens};

const NARROW: &str = "max-width: 500sp";
/// Too narrow for the list and the details side by side.
const MEDIUM: &str = "max-width: 859sp";

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Room {
    Narrow,
    Medium,
    #[default]
    Wide,
}

impl Window {
    pub(super) fn build(&self) {
        let imp = self.imp();
        self.build_header();
        self.build_selection_header();
        self.build_search();

        let banner = adw::Banner::builder().use_markup(false).build();
        banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.engine().retry_now()
        ));
        let space_banner = adw::Banner::builder().use_markup(false).button_label("_Free Up Space").build();
        space_banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.free_up_space()
        ));

        let plan_banner = self.build_plan_banner();

        let total = adw::Clamp::builder()
            .child(&imp.total.root)
            .maximum_size(836)
            .margin_top(6)
            .margin_start(12)
            .margin_end(12)
            .build();
        imp.total_revealer.set_child(Some(&total));
        imp.total_revealer.set_transition_type(gtk::RevealerTransitionType::SlideDown);

        for bar in [
            imp.header.upcast_ref::<gtk::Widget>(),
            imp.selection_header.upcast_ref(),
            banner.upcast_ref(),
            plan_banner.upcast_ref(),
            space_banner.upcast_ref(),
            imp.search_bar.upcast_ref(),
            imp.total_revealer.upcast_ref(),
            imp.filter_bar.upcast_ref(),
        ] {
            imp.view.add_top_bar(bar);
        }
        imp.view.add_bottom_bar(&imp.selection_bar);
        imp.view.set_reveal_bottom_bars(false);
        let _ = imp.banner.set(banner);
        let _ = imp.plan_banner.set(plan_banner);
        let _ = imp.space_banner.set(space_banner);
        self.build_pages();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&imp.pages);
        content.append(imp.clipboard_bar.get().unwrap());
        imp.view.set_content(Some(&content));

        let downloads = adw::NavigationPage::builder().title("Downloads").child(&imp.view).build();
        imp.split.set_sidebar(Some(&downloads));
        imp.split.set_collapsed(true);
        imp.split.set_min_sidebar_width(330.0);
        imp.split.set_max_sidebar_width(520.0);
        imp.split.set_sidebar_width_fraction(0.42);
        imp.split.connect_show_content_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |split| {
                // Went back with the button, a key or a gesture.
                if split.is_collapsed() && !split.shows_content() {
                    window.close_pane();
                }
            }
        ));
        imp.toasts.set_child(Some(&imp.split));
        self.set_content(Some(&imp.toasts));

        for condition in [MEDIUM, NARROW] {
            let condition = adw::BreakpointCondition::parse(condition).expect("a valid condition");
            self.add_breakpoint(adw::Breakpoint::new(condition));
        }
        self.connect_current_breakpoint_notify(|window| {
            let condition = window.current_breakpoint().and_then(|breakpoint| breakpoint.condition());
            window.imp().room.set(match condition.map(|condition| condition.to_str()).as_deref() {
                Some(NARROW) => Room::Narrow,
                Some(_) => Room::Medium,
                None => Room::Wide,
            });
            window.arrange();
            window.place_buttons();
        });

        self.accept_drops();
        self.add_controller(shortcuts(
            gtk::ShortcutScope::Local,
            // Text fields use some of these keys themselves and are asked first.
            &[
                ("<Control>v", "win.paste"),
                ("<Control>a", "win.select-all"),
                ("Delete", "win.remove-current"),
                ("KP_Delete", "win.remove-current"),
                ("Escape", "win.escape"),
                ("F2", "win.rename-current"),
                ("<Alt>Up", "win.move-current-up"),
                ("<Alt>Down", "win.move-current-down"),
            ],
        ));
        self.connect_suspended_notify(|window| window.draw_progress());
        self.connect_is_active_notify(Self::look_at_clipboard);
        every_second(self, |window: &Self| {
            window.count_down();
            window.ask_for_stats();
        });
    }

    fn build_header(&self) {
        let imp = self.imp();
        let add_button = gtk::Button::builder()
            .icon_name("list-add-symbolic")
            .tooltip_text("Add Download")
            .action_name("win.add")
            .build();
        imp.menu_button.set_icon_name("open-menu-symbolic");
        imp.menu_button.set_tooltip_text(Some("Main Menu"));
        imp.menu_button.set_primary(true);
        imp.menu_button.set_menu_model(Some(&menus::main_menu()));
        imp.statistics_button.set_icon_name("statistics-symbolic");
        imp.statistics_button.set_tooltip_text(Some("Statistics"));
        imp.statistics_button.set_action_name(Some("win.statistics"));
        imp.search_button.set_icon_name("system-search-symbolic");
        imp.search_button.set_tooltip_text(Some("Search"));
        imp.select_button.set_icon_name("selection-mode-symbolic");
        imp.select_button.set_tooltip_text(Some("Select Several"));
        imp.select_button.set_action_name(Some("win.select"));
        imp.title.set_title("Downloads");
        imp.header.set_title_widget(Some(&imp.title));
        imp.header.pack_start(&add_button);
        imp.header.pack_end(&imp.menu_button);
        imp.header.pack_end(&imp.statistics_button);
        imp.header.pack_end(&imp.search_button);
        imp.header.pack_end(&imp.select_button);

        let toggles = &imp.filter_toggles;
        for (name, label) in [("all", "All"), ("active", "Active"), ("finished", "Finished")] {
            toggles.add(adw::Toggle::builder().name(name).label(label).build());
        }
        toggles.set_active_name(Some("all"));
        self.build_category_button();
        imp.filter_bar.set_spacing(6);
        imp.filter_bar.set_halign(gtk::Align::Center);
        imp.filter_bar.set_margin_top(6);
        imp.filter_bar.set_margin_bottom(6);
        imp.filter_bar.append(toggles);
        imp.filter_bar.append(&imp.category_button);
        toggles.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Label("Show")]);
        toggles.connect_active_name_notify(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |toggles| window.set_filter(&toggles.active_name().unwrap_or_default())
        ));
    }

    fn build_search(&self) {
        let imp = self.imp();
        imp.search_entry.set_placeholder_text(Some("Search downloads"));
        imp.search_entry.update_property(&[gtk::accessible::Property::Label("Search downloads")]);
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
    }

    fn build_pages(&self) {
        let imp = self.imp();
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
            .vexpand(true)
            .build();
        let hint = self.browser_hint_bar();
        let list_and_hint = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        list_and_hint.append(&list_page);
        list_and_hint.append(&hint);
        let _ = imp.browser_hint.set(hint);

        // Pages that are not shown must not make the window wider.
        imp.pages.set_hhomogeneous(false);
        imp.pages.set_vhomogeneous(false);
        imp.pages.add_named(&adw::Bin::new(), Some("blank"));
        imp.pages.add_named(&starting_page, Some("starting"));
        imp.pages.add_named(&imp.failed_page, Some("failed"));
        imp.pages.add_named(&self.empty_page(), Some("empty"));
        imp.pages.add_named(&imp.no_match_page, Some("no-match"));
        imp.pages.add_named(&list_and_hint, Some("list"));
        imp.pages.set_vexpand(true);
        let clipboard_bar = self.build_clipboard_bar();
        clipboard_bar.set_visible(false);
        let _ = imp.clipboard_bar.set(clipboard_bar);
    }

    fn empty_page(&self) -> adw::StatusPage {
        let button = |label: &str, action: &str| {
            gtk::Button::builder()
                .label(label)
                .use_underline(true)
                .action_name(action)
                .halign(gtk::Align::Center)
                .css_classes(["pill"])
                .build()
        };
        let add = button("_Add Download", "win.add");
        add.add_css_class("suggested-action");
        let browser = button("Take Over _Browser Downloads", "win.browser-help");
        browser.set_can_shrink(true);
        let buttons = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        buttons.append(&add);
        buttons.append(&browser);
        let _ = self.imp().browser_hint_on_empty_page.set(browser.upcast());
        adw::StatusPage::builder()
            .icon_name("folder-download-symbolic")
            .title("No Downloads")
            .description(
                "Copy a link and press Ctrl+V here, or drop links and torrent files onto the window.",
            )
            .child(&buttons)
            .build()
    }

    fn browser_hint_bar(&self) -> gtk::Widget {
        let text = gtk::Label::new(Some("Take over downloads from your browser"));
        let show = gtk::Button::builder().label("Show How").action_name("win.browser-help").build();
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .tooltip_text("Do Not Show Again")
            .action_name("win.forget-browser-hint")
            .build();
        self.hint_bar("browser-extension-symbolic", &text, &show, &close)
    }

    /// A quiet line below the list with something to do about it.
    pub(super) fn hint_bar(
        &self,
        icon: &str,
        text: &gtk::Label,
        action: &gtk::Button,
        close: &gtk::Button,
    ) -> gtk::Widget {
        text.set_xalign(0.0);
        text.set_hexpand(true);
        text.set_wrap(true);
        text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        without_hyphens(text);
        let icon =
            gtk::Image::builder().icon_name(icon).accessible_role(gtk::AccessibleRole::Presentation).build();
        action.set_valign(gtk::Align::Center);
        close.set_valign(gtk::Align::Center);
        close.set_css_classes(&["flat", "circular"]);
        let message = gtk::Box::builder().spacing(12).hexpand(true).build();
        message.append(&icon);
        message.append(text);
        let buttons = gtk::Box::builder().spacing(6).build();
        buttons.append(action);
        buttons.append(close);
        let content = adw::WrapBox::builder()
            .child_spacing(12)
            .line_spacing(6)
            .justify(adw::JustifyMode::Fill)
            .justify_last_line(true)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(12)
            .margin_end(6)
            .build();
        content.append(&message);
        content.append(&buttons);
        let card = adw::Clamp::builder().maximum_size(836).child(&content).build();
        let bar = adw::Bin::builder().child(&card).css_classes(["toolbar", "hint-bar"]).build();
        bar.upcast()
    }

    pub(super) fn show_browser_hint(&self, has_list: bool) {
        let imp = self.imp();
        let wanted = self.memory().wants_browser_hint();
        let bar = imp.browser_hint.get().unwrap();
        // One such line is enough.
        bar.set_visible(wanted && has_list && !self.selecting() && imp.copied.borrow().is_empty());
        imp.browser_hint_on_empty_page.get().unwrap().set_visible(wanted);
    }

    /// Lets the split view show the pane beside the list or in its place.
    pub(super) fn arrange(&self) {
        let imp = self.imp();
        let is_open = imp.pane.get().is_some();
        let is_wide = imp.room.get() == Room::Wide;
        // Without a pane, the list has all the room.
        imp.split.set_collapsed(!is_open || !is_wide);
        if imp.split.shows_content() != is_open {
            imp.split.set_show_content(is_open);
        }
        if let Some(details) = imp.details.get() {
            details.set_closable(is_wide);
        }
        if let Some(statistics) = imp.statistics.get() {
            statistics.set_closable(is_wide);
        }
    }

    /// Whether the pane is next to the list.
    pub(super) fn is_split(&self) -> bool {
        !self.imp().split.is_collapsed()
    }

    pub(super) fn place_buttons(&self) {
        let imp = self.imp();
        let is_list_wide = imp.room.get() != Room::Narrow && !self.is_split();
        // Always in the menu, too.
        imp.select_button.set_visible(is_list_wide && imp.search_button.is_visible());
        imp.statistics_button.set_visible(imp.room.get() != Room::Narrow);
        for content in &*imp.selection_labels.borrow() {
            let label = if is_list_wide { content.tooltip_text() } else { None };
            content.set_label(&label.unwrap_or_default());
        }
        imp.category_label.set_visible(is_list_wide);
    }

    fn accept_drops(&self) {
        let target = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY | gdk::DragAction::LINK);
        target.set_types(&[gdk::FileList::static_type(), glib::Type::STRING]);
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
                window.offer(
                    crate::links::dropped(value),
                    "Only links, magnet links and torrent files can be added",
                )
            }
        ));
        self.add_controller(target);
    }
}
