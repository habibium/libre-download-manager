//! What is where in the dialog.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, glib};
use ldm_ipc::types::Settings;

use super::{AddDialog, CHECKSUM, MIRRORS, Many, WIDTH};
use crate::menus::{PRIORITIES, priority_label};
use crate::preferred_width::PreferredWidth;
use crate::speed::SpeedLimit;
use crate::times::Moment;
use crate::video::VideoSection;
use crate::widgets::{give_natural_height, spin_row};
use crate::{folder, links};

impl AddDialog {
    pub(super) fn build(&self, settings: &Settings) {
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

        imp.note.set_wrap(true);
        imp.note.set_xalign(0.0);
        imp.note.set_margin_top(6);
        imp.note.set_css_classes(&["caption", "dimmed"]);
        imp.note.set_visible(false);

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
            .description("Files, videos or torrents, each link on its own line")
            .header_suffix(&open)
            .build();
        links_group.add(&links_frame);
        links_group.add(&imp.error);
        links_group.add(&imp.note);
        self.build_answers();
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
        let groups = [
            &links_group,
            &imp.look,
            &self.video().root,
            &imp.many.get().unwrap().root,
            &imp.torrents_group,
            &file_group,
            &options_group,
        ];
        for group in groups {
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

    /// What can appear once it is known what the links are.
    fn build_answers(&self) {
        let imp = self.imp();
        let changed = glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move || dialog.refresh()
        );
        let video = VideoSection::new(imp.engine.get().unwrap(), changed.clone());
        video.set_settings(&self.settings().media);
        let _ = imp.video.set(video);
        let _ = imp.many.set(Many::new(changed));
        let look = adw::ButtonRow::builder()
            .title("_Look for a Video")
            .use_underline(true)
            .start_icon_name("video-x-generic-symbolic")
            .build();
        look.connect_activated(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.look_for_video()
        ));
        imp.look.add(&look);
        imp.look.set_visible(false);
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
        let folder = folder::display(&settings.download_dir);
        folder_row.set_subtitle(&match settings.sort_into_folders {
            true => format!("{folder}, sorted by category"),
            false => folder,
        });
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
        imp.unpack.set_title("Unpack When Finished");
        imp.unpack.set_subtitle("Archives, into a folder next to them");
        imp.unpack.set_active(settings.unpack);
        imp.later.set_title("Start Later");
        let moment = Moment::new();
        for row in [moment.day.upcast_ref::<gtk::Widget>(), moment.time.upcast_ref()] {
            imp.later.bind_property("active", row, "visible").sync_create().build();
        }
        imp.paused.set_title("Start Paused");
        imp.paused.set_subtitle("Waits in the list until you resume it");
        // Each of them says when it starts.
        for (row, other) in [(&imp.later, &imp.paused), (&imp.paused, &imp.later)] {
            row.connect_active_notify(glib::clone!(
                #[weak]
                other,
                move |row| {
                    if row.is_active() {
                        other.set_active(false);
                    }
                }
            ));
        }

        imp.options.set_title("More Options");
        imp.options.add_row(&imp.name);
        imp.options.add_row(&connections);
        imp.options.add_row(&speed.toggle);
        imp.options.add_row(&speed.value);
        imp.options.add_row(&imp.checksum);
        imp.options.add_row(&imp.mirrors);
        imp.options.add_row(&imp.unpack);
        imp.options.add_row(&imp.later);
        imp.options.add_row(&moment.day);
        imp.options.add_row(&moment.time);
        imp.options.add_row(&imp.paused);
        let _ = imp.moment.set(moment);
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
}
