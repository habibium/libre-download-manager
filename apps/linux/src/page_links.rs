//! Everything that a web page leads to, to choose from.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::{InspectPage, PageParams, error_code};
use ldm_ipc::types::{AddRequest, Link, LinkKind, MediaRequest, PageLinks, Settings};

use crate::add::link_entry;
use crate::adding::{Item, add_all, describe_failures};
use crate::category::{link_group, link_groups};
use crate::checklist::{CheckList, Entry};
use crate::engine::{Engine, Problem};
use crate::links;
use crate::video::QualityRows;
use crate::widgets::{Notice, capitalized};
use crate::window::Window;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PageLinksDialog {
        pub engine: OnceCell<Rc<Engine>>,
        pub window: glib::WeakRef<Window>,
        pub settings: OnceCell<Settings>,
        pub page: RefCell<PageLinks>,
        pub search: RefCell<Option<glib::JoinHandle<()>>>,
        pub busy: Cell<bool>,
        pub closed: Cell<bool>,

        pub address: adw::EntryRow,
        pub look: gtk::Button,
        pub stack: gtk::Stack,
        pub notice: Notice,
        pub groups: adw::WrapBox,
        pub list: OnceCell<CheckList>,
        pub folder: adw::EntryRow,
        pub quality: OnceCell<Rc<QualityRows>>,
        pub target: adw::PreferencesGroup,
        pub error: gtk::Label,
        pub add: gtk::Button,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PageLinksDialog {
        const NAME: &'static str = "LdmPageLinksDialog";
        type Type = super::PageLinksDialog;
        type ParentType = adw::Dialog;
    }

    impl ObjectImpl for PageLinksDialog {}
    impl WidgetImpl for PageLinksDialog {}
    impl AdwDialogImpl for PageLinksDialog {
        fn closed(&self) {
            self.closed.set(true);
            if let Some(search) = self.search.take() {
                search.abort();
            }
        }
    }
}

glib::wrapper! {
    pub struct PageLinksDialog(ObjectSubclass<imp::PageLinksDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PageLinksDialog {
    pub fn new(window: &Window, engine: &Rc<Engine>, settings: &Settings) -> Self {
        let dialog: Self = glib::Object::builder()
            .property("title", "Links on a Page")
            .property("content-width", 640)
            .property("content-height", 720)
            .build();
        let imp = dialog.imp();
        let _ = imp.engine.set(engine.clone());
        let _ = imp.settings.set(settings.clone());
        imp.window.set(Some(window));
        dialog.build();
        dialog.prefill();
        dialog
    }

    fn build(&self) {
        let imp = self.imp();
        let cancel = gtk::Button::with_mnemonic("_Cancel");
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                dialog.close();
            }
        ));
        imp.add.set_label("_Download");
        imp.add.set_use_underline(true);
        imp.add.set_can_shrink(true);
        imp.add.add_css_class("suggested-action");
        imp.add.set_sensitive(false);
        imp.add.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.submit()
        ));
        let header =
            adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
        header.pack_start(&cancel);
        header.pack_end(&imp.add);

        imp.address.set_title("Address of the Page");
        imp.address.set_input_purpose(gtk::InputPurpose::Url);
        imp.look.set_icon_name("system-search-symbolic");
        imp.look.set_tooltip_text(Some("Look for Links"));
        imp.look.set_valign(gtk::Align::Center);
        imp.look.add_css_class("flat");
        imp.look.set_sensitive(false);
        imp.address.add_suffix(&imp.look);
        imp.address.connect_changed(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |address| dialog.imp().look.set_sensitive(!address.text().trim().is_empty())
        ));
        imp.address.connect_entry_activated(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.look()
        ));
        imp.look.connect_clicked(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.look()
        ));
        let address = adw::PreferencesGroup::new();
        address.add(&imp.address);

        let content =
            gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).vexpand(true).build();
        content.set_margin_top(6);
        content.set_margin_bottom(12);
        content.set_margin_start(12);
        content.set_margin_end(12);
        content.append(&address);
        content.append(&self.build_stack());
        let clamp = adw::Clamp::builder().maximum_size(760).child(&content).build();
        let view = adw::ToolbarView::builder().content(&clamp).build();
        view.add_top_bar(&header);
        self.set_child(Some(&view));
        self.set_focus(Some(&imp.address));
    }

    fn build_stack(&self) -> gtk::Stack {
        let imp = self.imp();
        let start = adw::StatusPage::builder()
            .icon_name("insert-link-symbolic")
            .description("Lists the files, videos and torrents that a web page or an FTP folder leads to")
            .css_classes(["compact"])
            .build();
        let looking = adw::StatusPage::builder().title("Looking for Links…").css_classes(["compact"]).build();
        looking.set_paintable(Some(&adw::SpinnerPaintable::new(Some(&looking))));
        let trouble = adw::PreferencesGroup::builder().valign(gtk::Align::Start).build();
        imp.notice.root.add_css_class("card");
        trouble.add(&imp.notice.root);

        let list = CheckList::new("Links on the page", ("link", "links"), None);
        list.connect_chosen(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.refresh()
        ));
        list.add_css_class("card");
        list.set_overflow(gtk::Overflow::Hidden);
        list.set_vexpand(true);
        imp.groups.set_child_spacing(6);
        imp.groups.set_line_spacing(6);
        imp.folder.set_title("Folder for Them (Optional)");
        let quality = QualityRows::new("Videos As");
        quality.show_usual(&imp.settings.get().unwrap().media);
        imp.target.add(&imp.folder);
        imp.target.add(&quality.quality);
        imp.target.add(&quality.plays_everywhere);
        imp.error.set_wrap(true);
        imp.error.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        imp.error.set_xalign(0.0);
        imp.error.add_css_class("error");
        imp.error.set_visible(false);

        let found = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        found.append(&imp.groups);
        found.append(&list);
        found.append(&imp.target);
        found.append(&imp.error);
        let _ = imp.list.set(list);
        let _ = imp.quality.set(quality);

        imp.stack.set_vexpand(true);
        imp.stack.add_named(&start, Some("start"));
        imp.stack.add_named(&looking, Some("looking"));
        imp.stack.add_named(&trouble, Some("trouble"));
        imp.stack.add_named(&found, Some("found"));
        imp.stack.clone()
    }

    fn list(&self) -> &CheckList {
        self.imp().list.get().expect("set by build()")
    }

    /// Somebody who wants this has often just copied the address.
    fn prefill(&self) {
        let clipboard = self.clipboard();
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = dialog)]
            self,
            async move {
                let Ok(Some(text)) = clipboard.read_text_future().await else { return };
                let address = &dialog.imp().address;
                if let Some([link]) = links::only_links(&text).as_deref()
                    && !links::is_magnet(link)
                    && address.text().is_empty()
                {
                    address.set_text(link);
                    address.select_region(0, -1);
                }
            }
        ));
    }

    fn look(&self) {
        let imp = self.imp();
        let mut url = imp.address.text().trim().to_owned();
        if url.is_empty() || imp.busy.get() {
            return;
        }
        if !url.contains("://") {
            url.insert_str(0, "https://");
            imp.address.set_text(&url);
        }
        if let Some(search) = imp.search.take() {
            search.abort();
        }
        imp.page.take();
        imp.stack.set_visible_child_name("looking");
        self.refresh();
        let engine = imp.engine.get().unwrap().clone();
        let dialog = self.downgrade();
        let search = glib::spawn_future_local(async move {
            let page = PageParams { url, cookies: Vec::new() };
            let answer = engine.search::<InspectPage>(page).await;
            let Some(dialog) = dialog.upgrade() else { return };
            // Otherwise it would end itself.
            dialog.imp().search.take();
            match answer {
                Ok(page) if page.links.is_empty() => {
                    dialog.show_trouble("There are no links on this page", "", false);
                }
                Ok(page) => dialog.show(page),
                Err(problem) => dialog.show_problem(&problem),
            }
        });
        imp.search.replace(Some(search));
    }

    fn show_problem(&self, problem: &Problem) {
        let hint = match problem.code {
            Some(error_code::NEEDS_LOGIN) => {
                "The browser extension can list the links of pages for which you are logged in."
            }
            _ => "",
        };
        self.show_trouble(&capitalized(&problem.message), hint, true);
    }

    fn show_trouble(&self, reason: &str, hint: &str, is_worth_retrying: bool) {
        let notice = &self.imp().notice;
        notice.show("dialog-information-symbolic", reason, hint);
        notice.steps.remove_all();
        if is_worth_retrying {
            let retry = gtk::Button::with_mnemonic("_Try Again");
            retry.connect_clicked(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.look()
            ));
            notice.steps.append(&retry);
        }
        self.imp().stack.set_visible_child_name("trouble");
        notice.announce();
    }

    fn show(&self, page: PageLinks) {
        let imp = self.imp();
        let categories = &imp.settings.get().unwrap().categories;
        let entries = page.links.iter().map(|link| {
            let group = link_group(link, categories);
            Entry { group, ..link_entry(link) }
        });
        // Nobody wants all of a page, so nothing is chosen at first.
        self.list().set(entries.collect(), |_| false);
        self.show_groups(&link_groups(&page.links, categories), page.links.len());
        imp.folder.set_text(page.title.trim());
        imp.page.replace(page);
        imp.error.set_visible(false);
        imp.stack.set_visible_child_name("found");
        self.refresh();
        self.list().grab_focus();
    }

    fn show_groups(&self, groups: &[(String, usize)], all: usize) {
        let row = &self.imp().groups;
        row.remove_all();
        row.set_visible(groups.len() > 1);
        let mut first: Option<gtk::ToggleButton> = None;
        let everything = [("All".to_owned(), all, None)];
        let groups = groups.iter().map(|(name, count)| (name.clone(), *count, Some(name.clone())));
        for (name, count, group) in everything.into_iter().chain(groups) {
            let button = gtk::ToggleButton::builder()
                .label(format!("{name} {count}"))
                .css_classes(["chip"])
                .active(first.is_none())
                .build();
            button.set_group(first.as_ref());
            button.connect_toggled(glib::clone!(
                #[weak(rename_to = dialog)]
                self,
                move |button| {
                    if button.is_active() {
                        dialog.list().show_group(group.as_deref());
                    }
                }
            ));
            row.append(&button);
            first.get_or_insert(button);
        }
    }

    fn chosen(&self) -> Vec<Link> {
        let page = self.imp().page.borrow();
        self.list().chosen().into_iter().filter_map(|index| page.links.get(index)).cloned().collect()
    }

    fn refresh(&self) {
        let imp = self.imp();
        let chosen = self.chosen();
        let has_videos = chosen.iter().any(|link| link.kind == LinkKind::Media);
        let quality = imp.quality.get().unwrap();
        quality.quality.set_visible(has_videos);
        quality.plays_everywhere.set_visible(has_videos);
        imp.add.set_sensitive(!chosen.is_empty() && !imp.busy.get());
        imp.add.set_label(&match chosen.len() {
            0 => "_Download".to_owned(),
            count => format!("_Download {count}"),
        });
    }

    fn submit(&self) {
        let imp = self.imp();
        let chosen = self.chosen();
        let Some(window) = imp.window.upgrade().filter(|_| !chosen.is_empty() && !imp.busy.get()) else {
            return;
        };
        let settings = imp.settings.get().unwrap();
        let folder = Some(imp.folder.text().trim().to_owned()).filter(|folder| !folder.is_empty());
        let media = MediaRequest {
            subtitles: settings.media.subtitles.clone(),
            ..imp.quality.get().unwrap().request()
        };
        let items = chosen.iter().map(|link| Item {
            name: link.filename.clone().unwrap_or_else(|| links::without_password(&link.url)),
            request: AddRequest {
                folder: folder.clone(),
                media: (link.kind == LinkKind::Media).then(|| media.clone()),
                referrer: Some(imp.address.text().trim().to_owned()),
                ..AddRequest::new(link.url.as_str())
            },
        });
        let items: Vec<Item> = items.collect();
        let total = items.len();
        imp.busy.set(true);
        imp.stack.set_sensitive(false);
        imp.address.set_sensitive(false);
        imp.error.set_visible(false);
        self.refresh();
        let engine = imp.engine.get().unwrap().clone();
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = dialog)]
            self,
            async move {
                let imp = dialog.imp();
                let progress = |done: usize| imp.add.set_label(&format!("{} of {total}", done + 1));
                let outcome = add_all(&window, &engine, &dialog, items, progress, || imp.closed.get()).await;
                imp.busy.set(false);
                imp.stack.set_sensitive(true);
                imp.address.set_sensitive(true);
                dialog.refresh();
                if let Some(id) = outcome.newest {
                    window.reveal(id);
                }
                if outcome.failures.is_empty() {
                    dialog.force_close();
                    return;
                }
                let message = describe_failures(total, &outcome.failures);
                if imp.closed.get() {
                    return window.show_message(&message);
                }
                imp.error.set_text(&message);
                imp.error.set_visible(true);
                imp.error.announce(&message, gtk::AccessibleAnnouncementPriority::High);
            }
        ));
    }
}
