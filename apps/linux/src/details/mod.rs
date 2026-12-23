//! Everything about one download, next to the list or as a page of its own.

mod about;
mod hero;
mod parts;
mod peers;
mod sources;
mod speed;

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::{Details, Id, SelectFiles, SelectFilesParams};
use ldm_ipc::types::{DownloadDetails, DownloadId, DownloadInfo, DownloadState, TorrentFile};

use crate::engine::Engine;
use crate::files::FileTree;
use crate::menus;
use crate::model::Download;
use crate::ticker::every_second;
use crate::widgets::scrolling;
use crate::window::Window;
use about::AboutSection;
use hero::Hero;
use parts::PartsSection;
use peers::PeersSection;
use sources::SourcesSection;
use speed::SpeedSection;

/// Several files are usually chosen in a row.
const CHOICE_DELAY: Duration = Duration::from_millis(700);
/// From here on, the name is no longer visible on the page itself.
const NAME_HEIGHT: f64 = 60.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct DetailsPage {
        pub engine: OnceCell<Rc<Engine>>,
        pub download: RefCell<Option<(Download, glib::SignalHandlerId)>>,
        pub details: RefCell<Option<DownloadDetails>>,
        /// Not drawn yet.
        pub newest: RefCell<Option<DownloadDetails>>,
        /// State of the download when the details were asked for.
        pub asked_in: Cell<Option<DownloadState>>,
        pub is_asking: Cell<bool>,
        pub limit_of_all: Cell<u64>,
        pub choice: RefCell<Option<glib::SourceId>>,
        /// Choices of files that the engine has not confirmed yet.
        pub choices_on_their_way: Cell<u32>,

        pub header: adw::HeaderBar,
        pub title: adw::WindowTitle,
        pub close: gtk::Button,
        pub menu: gtk::MenuButton,
        pub scroller: OnceCell<gtk::ScrolledWindow>,
        pub hero: Hero,
        pub speed: SpeedSection,
        pub parts: PartsSection,
        pub sources: SourcesSection,
        pub files_group: adw::PreferencesGroup,
        pub files: OnceCell<FileTree>,
        pub peers: OnceCell<Rc<PeersSection>>,
        pub about: AboutSection,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DetailsPage {
        const NAME: &'static str = "LdmDetailsPage";
        type Type = super::DetailsPage;
        type ParentType = adw::NavigationPage;
    }

    impl ObjectImpl for DetailsPage {}
    impl WidgetImpl for DetailsPage {}
    impl NavigationPageImpl for DetailsPage {}
}

glib::wrapper! {
    pub struct DetailsPage(ObjectSubclass<imp::DetailsPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl DetailsPage {
    pub fn new(engine: &Rc<Engine>) -> Self {
        let page: Self = glib::Object::builder().property("title", "Details").build();
        let _ = page.imp().engine.set(engine.clone());
        page.build();
        page
    }

    fn build(&self) {
        let imp = self.imp();
        imp.close.set_icon_name("sidebar-show-right-symbolic");
        imp.close.set_tooltip_text(Some("Close Details"));
        imp.close.set_action_name(Some("win.close-pane"));
        imp.menu.set_icon_name("view-more-symbolic");
        imp.menu.set_tooltip_text(Some("More Actions"));
        imp.menu.set_create_popup_func(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |button| {
                let menu = page.info().map(|info| menus::for_download(&page, &info));
                button.set_menu_model(menu.as_ref());
            }
        ));
        imp.header.set_title_widget(Some(&imp.title));
        imp.header.set_show_title(false);
        imp.header.pack_start(&imp.close);
        imp.header.pack_end(&imp.menu);

        let files = FileTree::new(true);
        files.add_css_class("card");
        files.set_overflow(gtk::Overflow::Hidden);
        files.connect_chosen(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.files_chosen()
        ));
        imp.files_group.set_title("Files");
        imp.files_group.add(&files);
        let peers = PeersSection::new();

        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(24).build();
        content.append(&imp.hero.root);
        for section in [
            &imp.speed.root,
            &imp.parts.root,
            &imp.sources.root,
            &imp.files_group,
            &peers.root,
            &imp.about.root,
        ] {
            content.append(section);
        }
        let _ = imp.files.set(files);
        let _ = imp.peers.set(peers);

        let scroller = scrolling(&content);
        scroller.vadjustment().connect_value_changed(glib::clone!(
            #[weak(rename_to = header)]
            imp.header,
            move |adjustment| header.set_show_title(adjustment.value() > NAME_HEIGHT)
        ));
        let view = adw::ToolbarView::builder().content(&scroller).build();
        view.add_top_bar(&imp.header);
        self.set_child(Some(&view));
        let _ = imp.scroller.set(scroller);

        every_second(self, |page: &Self| page.ask_if_needed());
    }

    /// Without room for the list next to it, the page has a button to go back instead.
    pub fn set_closable(&self, closable: bool) {
        self.imp().close.set_visible(closable);
    }

    pub fn set_limit_of_all(&self, limit: u64) {
        self.imp().limit_of_all.set(limit);
    }

    pub fn info(&self) -> Option<Rc<DownloadInfo>> {
        self.imp().download.borrow().as_ref().map(|(download, _)| download.info())
    }

    pub fn id(&self) -> Option<DownloadId> {
        self.info().map(|info| info.id)
    }

    pub fn show(&self, download: &Download) {
        let imp = self.imp();
        if imp.download.borrow().as_ref().is_some_and(|(shown, _)| shown == download) {
            return;
        }
        self.clear();
        let handler = download.connect_changed(glib::clone!(
            #[weak(rename_to = page)]
            self,
            move |_| page.refresh()
        ));
        imp.download.replace(Some((download.clone(), handler)));
        imp.scroller.get().unwrap().vadjustment().set_value(0.0);
        // Until the answer is there, nothing of the download shown before may be left.
        self.show_details(DownloadDetails::default());
        imp.asked_in.set(None);
        self.refresh();
        if self.is_mapped() {
            self.ask_if_needed();
        }
    }

    pub fn clear(&self) {
        let imp = self.imp();
        self.send_choice();
        if let Some((download, handler)) = imp.download.take() {
            download.disconnect(handler);
        }
        imp.details.take();
        imp.newest.take();
    }

    fn refresh(&self) {
        let imp = self.imp();
        let Some(info) = self.info() else { return };
        if self.title() != info.filename {
            self.set_title(&info.filename);
            imp.title.set_title(&info.filename);
        }
        imp.hero.show(&info);
        imp.about.show(&info, imp.details.borrow().as_ref());
        if imp.asked_in.get().is_some_and(|state| state != info.state) {
            self.ask_if_needed();
        }
    }

    /// What has come to rest looks the same every second.
    fn ask_if_needed(&self) {
        let imp = self.imp();
        let (Some(info), Some(engine)) = (self.info(), imp.engine.get().cloned()) else { return };
        let is_moving = info.state.is_active() || info.state == DownloadState::Seeding;
        if imp.is_asking.get() || (!is_moving && imp.asked_in.get() == Some(info.state)) {
            return;
        }
        imp.is_asking.set(true);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = page)]
            self,
            async move {
                let answer = engine.ask::<Details>(Id { id: info.id }).await;
                page.imp().is_asking.set(false);
                if page.id() != Some(info.id) {
                    return page.ask_if_needed();
                }
                // Without an answer, the page still shows what the list knows.
                if let Ok(details) = answer {
                    page.received(details, info.state);
                }
            }
        ));
    }

    fn received(&self, details: DownloadDetails, state: DownloadState) {
        let imp = self.imp();
        imp.newest.replace(Some(details));
        let is_news = imp.asked_in.replace(Some(state)) != Some(state);
        match self.root().and_downcast::<Window>().filter(|_| !is_news) {
            Some(window) => window.schedule_progress(),
            None => self.draw(),
        }
    }

    /// Shows the latest answer.
    pub fn draw(&self) {
        if let Some(details) = self.imp().newest.take() {
            self.show_details(details);
        }
    }

    fn show_details(&self, details: DownloadDetails) {
        let imp = self.imp();
        let Some(info) = self.info() else { return };
        imp.speed.show(&info, &details, imp.limit_of_all.get());
        imp.parts.show(&info, &details);
        imp.sources.show(&details);
        imp.peers.get().unwrap().show(details.torrent.as_ref());
        let files = details.torrent.as_ref().map(|torrent| torrent.files.as_slice()).unwrap_or_default();
        self.show_files(files);
        imp.about.show(&info, Some(&details));
        imp.details.replace(Some(details));
    }

    fn show_files(&self, files: &[TorrentFile]) {
        let imp = self.imp();
        imp.files_group.set_visible(!files.is_empty());
        if files.is_empty() {
            return;
        }
        let tree = imp.files.get().unwrap();
        tree.show(files);
        let chosen = files.iter().filter(|file| file.selected).map(|file| file.index);
        let is_undecided = imp.choice.borrow().is_some() || imp.choices_on_their_way.get() > 0;
        if !is_undecided && !chosen.eq(tree.chosen()) {
            tree.reset(files);
        }
        self.describe_files();
    }

    fn describe_files(&self) {
        let summary = self.imp().files.get().unwrap().summary();
        self.imp().files_group.set_description(Some(&summary));
    }

    fn files_chosen(&self) {
        let imp = self.imp();
        if let Some(timer) = imp.choice.take() {
            timer.remove();
        }
        if imp.files.get().unwrap().chosen().is_empty() {
            self.say("At least one file has to be chosen");
            return self.forget_choice();
        }
        self.describe_files();
        let timer = glib::timeout_add_local_once(
            CHOICE_DELAY,
            glib::clone!(
                #[weak(rename_to = page)]
                self,
                move || {
                    page.imp().choice.take();
                    page.choose_files();
                }
            ),
        );
        imp.choice.replace(Some(timer));
    }

    /// Does not wait any longer.
    fn send_choice(&self) {
        if let Some(timer) = self.imp().choice.take() {
            timer.remove();
            self.choose_files();
        }
    }

    fn choose_files(&self) {
        let (Some(id), Some(engine)) = (self.id(), self.imp().engine.get().cloned()) else { return };
        let files = self.imp().files.get().unwrap().chosen();
        let on_their_way = &self.imp().choices_on_their_way;
        on_their_way.set(on_their_way.get() + 1);
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = page)]
            self,
            async move {
                let result = engine.call::<SelectFiles>(SelectFilesParams { id, files }).await;
                let on_their_way = &page.imp().choices_on_their_way;
                on_their_way.set(on_their_way.get() - 1);
                if let Err(message) = result {
                    page.say(&message);
                    if page.id() == Some(id) {
                        page.forget_choice();
                    }
                }
            }
        ));
    }

    fn forget_choice(&self) {
        let imp = self.imp();
        let details = imp.details.borrow();
        if let Some(torrent) = details.as_ref().and_then(|details| details.torrent.as_ref()) {
            imp.files.get().unwrap().reset(&torrent.files);
            self.describe_files();
        }
    }

    fn say(&self, message: &str) {
        let _ = self.activate_action("win.say", Some(&message.to_variant()));
    }
}
