use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, glib};
use ldm_ipc::types::{AddRequest, DownloadId, Settings};

use crate::engine::Engine;
use crate::preferred_width::PreferredWidth;
use crate::speed::SpeedLimit;
use crate::window::Window;
use crate::{folder, links};

const WIDTH: i32 = 480;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct AddDialog {
        pub engine: OnceCell<Rc<Engine>>,
        pub window: glib::WeakRef<Window>,
        pub default_connections: Cell<u32>,
        /// `None` leaves the choice to the engine's settings.
        pub folder: RefCell<Option<PathBuf>>,
        pub busy: Cell<bool>,
        pub closed: Cell<bool>,

        pub links: gtk::TextView,
        /// Keeps hyphens out of wrapped links.
        pub plain_wrapping: OnceCell<gtk::TextTag>,
        pub error: gtk::Label,
        pub name: adw::EntryRow,
        pub folder_row: OnceCell<adw::ActionRow>,
        pub connections: OnceCell<adw::SpinRow>,
        pub speed: OnceCell<SpeedLimit>,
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
    pub fn new(window: &Window, engine: &Rc<Engine>, settings: &Settings, links: &[String]) -> Self {
        let dialog: Self = glib::Object::builder()
            .property("title", "Add Download")
            .property("follows-content-size", true)
            .build();
        let imp = dialog.imp();
        let _ = imp.engine.set(engine.clone());
        imp.window.set(Some(window));
        imp.default_connections.set(settings.connections);
        dialog.build(settings);
        if links.is_empty() {
            dialog.prefill_from_clipboard();
        } else {
            dialog.add_links(links);
        }
        dialog
    }

    fn build(&self, settings: &Settings) {
        let imp = self.imp();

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

        let links_group = adw::PreferencesGroup::builder()
            .title("Links")
            .description("Put each link on its own line")
            .build();
        links_group.add(&links_frame);
        links_group.add(&imp.error);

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
        let file_group = adw::PreferencesGroup::new();
        file_group.add(&imp.name);
        file_group.add(&folder_row);
        let _ = imp.folder_row.set(folder_row);

        let connections = adw::SpinRow::with_range(1.0, Settings::MAX_CONNECTIONS.into(), 1.0);
        connections.set_title("Connections");
        connections.set_value(settings.connections.into());
        let speed = SpeedLimit::new("");
        let options = adw::ExpanderRow::builder().title("More Options").build();
        options.add_row(&connections);
        options.add_row(&speed.toggle);
        options.add_row(&speed.value);
        let options_group = adw::PreferencesGroup::new();
        options_group.add(&options);
        let _ = imp.connections.set(connections);
        let _ = imp.speed.set(speed);

        imp.form.set_orientation(gtk::Orientation::Vertical);
        imp.form.set_spacing(18);
        imp.form.set_margin_top(6);
        imp.form.set_margin_bottom(18);
        imp.form.set_margin_start(12);
        imp.form.set_margin_end(12);
        imp.form.append(&links_group);
        imp.form.append(&file_group);
        imp.form.append(&options_group);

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

        let scroller = gtk::ScrolledWindow::builder()
            .child(&imp.form)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .build();
        let view = adw::ToolbarView::builder().content(&scroller).build();
        view.add_top_bar(&header);
        let page = adw::Bin::builder().child(&view).build();
        page.set_layout_manager(Some(PreferredWidth::new(WIDTH)));
        self.set_child(Some(&page));
        self.set_default_widget(Some(&imp.add_button));
        self.set_focus(Some(&imp.links));
    }

    fn text(&self) -> String {
        let buffer = self.imp().links.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).into()
    }

    /// Appends to what is already there.
    pub fn add_links(&self, links: &[String]) {
        let mut lines = links::lines(&self.text());
        lines.extend(links.iter().filter(|link| !lines.contains(link)).cloned().collect::<Vec<_>>());
        self.imp().links.buffer().set_text(&lines.join("\n"));
    }

    fn prefill_from_clipboard(&self) {
        let clipboard = self.clipboard();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            async move {
                let Ok(Some(text)) = clipboard.read_text_future().await else { return };
                let Some(links) = links::only_links(&text) else { return };
                if dialog.text().is_empty() {
                    dialog.add_links(&links);
                    // Typing replaces the suggestion.
                    let buffer = dialog.imp().links.buffer();
                    buffer.select_range(&buffer.start_iter(), &buffer.end_iter());
                }
            }
        ));
    }

    fn links_changed(&self) {
        let imp = self.imp();
        let buffer = imp.links.buffer();
        buffer.apply_tag(imp.plain_wrapping.get().unwrap(), &buffer.start_iter(), &buffer.end_iter());
        let count = links::lines(&self.text()).len();
        imp.add_button.set_sensitive(count > 0 && !imp.busy.get());
        // One name cannot fit several files.
        imp.name.set_visible(count <= 1);
        imp.error.set_visible(false);
    }

    /// Enter submits a single link, but starts a new line once there are several.
    fn key_pressed(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter);
        let submits = modifiers.contains(gdk::ModifierType::CONTROL_MASK)
            || (!modifiers.contains(gdk::ModifierType::SHIFT_MASK)
                && self.imp().links.buffer().line_count() == 1);
        if !enter || !submits {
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

    fn request(&self, link: &str, single: bool) -> AddRequest {
        let imp = self.imp();
        let name = imp.name.text();
        let connections = imp.connections.get().unwrap().value() as u32;
        AddRequest {
            filename: Some(name.trim().to_owned()).filter(|name| single && !name.is_empty()),
            directory: imp.folder.borrow().clone(),
            connections: Some(connections)
                .filter(|&connections| connections != imp.default_connections.get()),
            speed_limit: imp.speed.get().unwrap().get(),
            ..AddRequest::new(link)
        }
    }

    fn submit(&self) {
        let imp = self.imp();
        let links = links::lines(&self.text());
        if links.is_empty() || imp.busy.get() {
            return;
        }
        imp.connections.get().unwrap().update();
        imp.speed.get().unwrap().commit();
        imp.error.set_visible(false);
        let requests: Vec<AddRequest> =
            links.iter().map(|link| self.request(link, links.len() == 1)).collect();
        self.set_busy(true);

        let engine = imp.engine.get().unwrap().clone();
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = dialog)]
            self,
            async move {
                let mut failures = Vec::new();
                let mut newest = None;
                for request in requests {
                    if dialog.imp().closed.get() {
                        break;
                    }
                    let link = request.url.clone();
                    match engine.add(request).await {
                        Ok(info) => newest = Some(info.id),
                        Err(message) => failures.push((link, message)),
                    }
                }
                dialog.finished(links.len(), newest, &failures);
            }
        ));
    }

    fn finished(&self, total: usize, newest: Option<DownloadId>, failures: &[(String, String)]) {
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
                window.show_message(&failures[0].1);
            }
            return;
        }
        self.set_busy(false);
        if failures.len() < total {
            let left: Vec<&str> = failures.iter().map(|(link, _)| link.as_str()).collect();
            imp.links.buffer().set_text(&left.join("\n"));
        }
        self.show_error(&describe_failures(total, failures));
        imp.links.grab_focus();
    }
}

/// Names the links only if there is more than one it could be about.
fn describe_failures(total: usize, failures: &[(String, String)]) -> String {
    const SHOWN: usize = 3;
    if total == 1 {
        return failures[0].1.clone();
    }
    let mut lines = vec![format!("{} of {total} links could not be added:", failures.len())];
    lines.extend(failures.iter().take(SHOWN).map(|(link, message)| format!("{link}: {message}")));
    if failures.len() > SHOWN {
        lines.push(format!("… and {} more", failures.len() - SHOWN));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failures(count: usize) -> Vec<(String, String)> {
        (1..=count).map(|n| (format!("ftp://a.test/{n}"), "Unsupported address".into())).collect()
    }

    #[test]
    fn a_single_failure_needs_no_link() {
        assert_eq!(describe_failures(1, &failures(1)), "Unsupported address");
    }

    #[test]
    fn several_failures_are_listed_but_not_endlessly() {
        assert_eq!(
            describe_failures(4, &failures(1)),
            "1 of 4 links could not be added:\nftp://a.test/1: Unsupported address"
        );
        let text = describe_failures(9, &failures(5));
        assert_eq!(text.lines().count(), 5);
        assert!(text.ends_with("… and 2 more"));
    }
}
