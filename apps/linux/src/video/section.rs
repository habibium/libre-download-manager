//! The part of a dialog that looks at a page and asks how to fetch the video on it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
use ldm_ipc::protocol::{InspectMedia, PageParams, error_code};
use ldm_ipc::types::{AddRequest, MediaPreview, MediaSettings, Subtitle};

use super::language::is_wanted;
use super::programs::listed;
use super::{ProgramsCard, QualityRows, Standing, facts, length, picture};
use crate::checklist::{CheckList, Entry};
use crate::engine::{Engine, Problem};
use crate::links;
use crate::widgets::{Notice, capitalized, without_hyphens};

const PICTURE: (i32, i32) = (128, 72);
const TALLEST_LIST: i32 = 300;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    Looking,
    Found,
    NeedsPrograms,
    /// Nothing to fetch as a video, so the address may still be a file.
    NoVideo,
    Failed,
}

pub struct VideoSection {
    pub root: adw::PreferencesGroup,
    engine: Rc<Engine>,
    settings: RefCell<MediaSettings>,
    stage: Cell<Stage>,
    url: RefCell<String>,
    preview: RefCell<MediaPreview>,
    search: RefCell<Option<glib::JoinHandle<()>>>,
    waiting: RefCell<Vec<async_channel::Sender<()>>>,
    changed: Box<dyn Fn()>,

    head: adw::PreferencesRow,
    picture: gtk::Picture,
    place: gtk::Stack,
    title: gtk::Label,
    facts: gtk::Label,
    notice: Notice,
    notice_row: adw::PreferencesRow,
    programs: ProgramsCard,
    programs_row: adw::PreferencesRow,
    /// The video could be had in a better quality.
    lacks_programs: Cell<bool>,
    quality: Rc<QualityRows>,
    subtitles_row: adw::ExpanderRow,
    subtitles: CheckList,
    videos_row: adw::PreferencesRow,
    videos: CheckList,
}

impl VideoSection {
    /// `changed` hears of everything that decides what can be added.
    pub fn new(engine: &Rc<Engine>, changed: impl Fn() + 'static) -> Rc<Self> {
        Rc::new_cyclic(|weak: &std::rc::Weak<Self>| {
            let programs_changed = {
                let weak = weak.clone();
                move |standing| {
                    if let Some(section) = weak.upgrade() {
                        section.programs_changed(standing);
                    }
                }
            };
            Self {
                root: adw::PreferencesGroup::builder().visible(false).build(),
                engine: engine.clone(),
                settings: RefCell::default(),
                stage: Cell::default(),
                url: RefCell::default(),
                preview: RefCell::default(),
                search: RefCell::default(),
                waiting: RefCell::default(),
                changed: Box::new(changed),
                head: plain_row(),
                picture: gtk::Picture::new(),
                place: gtk::Stack::new(),
                title: gtk::Label::new(None),
                facts: gtk::Label::new(None),
                notice: Notice::default(),
                notice_row: plain_row(),
                programs: ProgramsCard::new(engine, programs_changed),
                programs_row: plain_row(),
                lacks_programs: Cell::default(),
                quality: QualityRows::new("Quality"),
                subtitles_row: adw::ExpanderRow::builder().title("Subtitles").build(),
                subtitles: CheckList::new("Subtitles", ("language", "languages"), Some(TALLEST_LIST)),
                videos_row: plain_row(),
                videos: CheckList::new("Videos", ("video", "videos"), Some(TALLEST_LIST)),
            }
        })
        .built()
    }

    fn built(self: Rc<Self>) -> Rc<Self> {
        self.build_head();
        self.notice_row.set_child(Some(&self.notice.root));
        self.programs_row.set_child(Some(&self.programs.root));
        self.subtitles_row.add_row(&self.subtitles);
        self.videos_row.set_child(Some(&self.videos));
        for row in [
            self.head.upcast_ref::<gtk::Widget>(),
            self.notice_row.upcast_ref(),
            self.programs_row.upcast_ref(),
            self.videos_row.upcast_ref(),
            self.quality.quality.upcast_ref(),
            self.quality.plays_everywhere.upcast_ref(),
            self.subtitles_row.upcast_ref(),
        ] {
            self.root.add(row);
        }
        self.subtitles.connect_chosen(glib::clone!(
            #[weak(rename_to = section)]
            self,
            move |_| section.describe_subtitles()
        ));
        self.videos.connect_chosen(glib::clone!(
            #[weak(rename_to = section)]
            self,
            move |_| (section.changed)()
        ));
        self
    }

    fn build_head(&self) {
        let (width, height) = PICTURE;
        let icon = gtk::Image::builder()
            .icon_name("video-x-generic-symbolic")
            .pixel_size(32)
            .css_classes(["dimmed"])
            .build();
        self.picture.set_content_fit(gtk::ContentFit::Cover);
        self.picture.set_accessible_role(gtk::AccessibleRole::Presentation);
        // Its own size must not count, which is that of the picture.
        let frame = gtk::Box::builder().width_request(width).height_request(height).build();
        let overlay = gtk::Overlay::builder().child(&frame).build();
        overlay.add_overlay(&self.picture);
        self.place.add_named(&icon, Some("icon"));
        self.place.add_named(&adw::Spinner::new(), Some("spinner"));
        self.place.add_named(&overlay, Some("picture"));
        self.place.set_size_request(width, height);
        self.place.set_valign(gtk::Align::Start);
        self.place.set_overflow(gtk::Overflow::Hidden);
        self.place.add_css_class("video-picture");
        self.place.set_accessible_role(gtk::AccessibleRole::Presentation);

        self.title.set_xalign(0.0);
        self.title.set_wrap(true);
        self.title.set_wrap_mode(pango::WrapMode::WordChar);
        self.title.set_lines(3);
        self.title.set_ellipsize(pango::EllipsizeMode::End);
        self.title.add_css_class("heading");
        without_hyphens(&self.title);
        self.facts.set_xalign(0.0);
        self.facts.set_wrap(true);
        self.facts.set_wrap_mode(pango::WrapMode::WordChar);
        self.facts.set_css_classes(&["caption", "dimmed"]);
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        text.append(&self.title);
        text.append(&self.facts);
        let content = gtk::Box::builder()
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        content.append(&self.place);
        content.append(&text);
        self.head.set_child(Some(&content));
    }

    pub fn set_settings(&self, settings: &MediaSettings) {
        self.settings.replace(settings.clone());
    }

    pub fn stage(&self) -> Stage {
        self.stage.get()
    }

    /// Looks at a page, unless that is what it shows already.
    pub fn look(self: &Rc<Self>, url: &str) {
        if self.stage() != Stage::Idle && *self.url.borrow() == url {
            return;
        }
        self.url.replace(url.to_owned());
        self.look_again();
    }

    fn look_again(self: &Rc<Self>) {
        self.end_search();
        self.preview.take();
        self.title.set_text("Looking for the video…");
        self.facts.set_text(&links::host(&self.url.borrow()).unwrap_or_default());
        self.place.set_visible_child_name("spinner");
        self.set_stage(Stage::Looking);
        let (engine, url) = (self.engine.clone(), self.url.borrow().clone());
        let section = Rc::downgrade(self);
        let search = glib::spawn_future_local(async move {
            let page = PageParams { url, cookies: Vec::new() };
            let answer = engine.search::<InspectMedia>(page).await;
            let Some(section) = section.upgrade() else { return };
            // Otherwise it would end itself below.
            section.search.take();
            match answer {
                Ok(preview) => section.show(preview).await,
                Err(problem) => section.show_problem(&problem),
            }
        });
        self.search.replace(Some(search));
    }

    fn programs_changed(self: &Rc<Self>, standing: Standing) {
        let is_shown = matches!(self.stage(), Stage::Found | Stage::NeedsPrograms);
        // They may also have come from elsewhere in the meantime.
        let is_there_now = self.stage() == Stage::NeedsPrograms && standing != Standing::Missing;
        if is_shown && (standing == Standing::Arrived || is_there_now) {
            return self.look_again();
        }
        self.lacks_programs.set(standing == Standing::Incomplete);
        self.show_programs();
    }

    fn show_programs(&self) {
        let is_better_with = self.stage() == Stage::Found && self.lacks_programs.get();
        self.programs_row.set_visible(self.stage() == Stage::NeedsPrograms || is_better_with);
    }

    pub fn forget(&self) {
        self.end_search();
        if self.stage() != Stage::Idle {
            self.preview.take();
            self.set_stage(Stage::Idle);
        }
    }

    fn end_search(&self) {
        if let Some(search) = self.search.take() {
            search.abort();
        }
    }

    /// Returns when there is nothing left to wait for.
    pub async fn settled(&self) {
        while self.stage() == Stage::Looking {
            let (sender, receiver) = async_channel::bounded(1);
            self.waiting.borrow_mut().push(sender);
            let _ = receiver.recv().await;
        }
    }

    fn set_stage(&self, stage: Stage) {
        self.stage.set(stage);
        let is_found = stage == Stage::Found;
        let preview = self.preview.borrow();
        self.root.set_visible(stage != Stage::Idle);
        self.root.set_title(if preview.entries.is_empty() { "Video" } else { "Videos" });
        let folder = match preview.entries.is_empty() {
            true => String::new(),
            false => format!("They go into the folder “{}”", preview.title),
        };
        self.root.set_description(Some(&glib::markup_escape_text(&folder)));
        self.head.set_visible(matches!(stage, Stage::Looking | Stage::Found));
        self.notice_row.set_visible(matches!(stage, Stage::NoVideo | Stage::Failed));
        self.show_programs();
        self.quality.quality.set_visible(is_found);
        self.quality.plays_everywhere.set_visible(is_found && has_picture(&preview));
        self.subtitles_row.set_visible(is_found && !preview.subtitles.is_empty());
        self.videos_row.set_visible(is_found && !preview.entries.is_empty());
        drop(preview);
        if stage != Stage::Looking {
            self.waiting.take();
        }
        (self.changed)();
    }

    async fn show(&self, mut preview: MediaPreview) {
        let picture = preview.thumbnail.take();
        self.title.set_text(if preview.title.is_empty() { "Video" } else { &preview.title });
        self.facts.set_text(&facts(&preview));
        self.place.set_visible_child_name("icon");
        let settings = self.settings.borrow().clone();
        self.quality.show_offered(&preview, &settings);

        // Written by people first, because the others are often many.
        preview.subtitles.sort_by_key(|subtitle| {
            (!is_wanted(&subtitle.language, &settings.subtitles), subtitle.is_automatic)
        });
        let subtitles = preview.subtitles.iter().map(|subtitle| Entry {
            title: subtitle_name(subtitle),
            note: if subtitle.is_automatic { "Automatic".into() } else { String::new() },
            ..Entry::default()
        });
        self.subtitles.set(subtitles.collect(), |index| {
            is_wanted(&preview.subtitles[index].language, &settings.subtitles)
        });
        let videos = preview.entries.iter().enumerate().map(|(index, entry)| Entry {
            title: if entry.title.is_empty() { format!("Video {}", index + 1) } else { entry.title.clone() },
            note: entry.duration.map(length).unwrap_or_default(),
            ..Entry::default()
        });
        self.videos.set(videos.collect(), |_| true);
        let announcement = format!("{}, {}", self.title.text(), self.facts.text());
        self.preview.replace(preview);
        self.describe_subtitles();
        self.set_stage(Stage::Found);
        self.programs.look();
        self.title.announce(&announcement, gtk::AccessibleAnnouncementPriority::Medium);

        if let Some(picture) = picture
            && let Some(texture) = picture::decode(picture).await
            && self.stage() == Stage::Found
        {
            self.picture.set_paintable(Some(texture.upcast_ref::<gdk::Paintable>()));
            self.place.set_visible_child_name("picture");
        }
    }

    fn show_problem(self: &Rc<Self>, problem: &Problem) {
        if problem.code == Some(error_code::NEEDS_TOOLS) {
            self.set_stage(Stage::NeedsPrograms);
            return self.programs.look();
        }
        let trouble = Trouble::of(problem);
        let url = self.url.borrow().clone();
        self.notice.show(trouble.icon, &capitalized(&problem.message), trouble.hint);
        self.notice.steps.remove_all();
        if trouble.is_worth_retrying {
            let retry = gtk::Button::with_mnemonic("_Try Again");
            retry.connect_clicked(glib::clone!(
                #[weak(rename_to = section)]
                self,
                move |_| section.look_again()
            ));
            self.notice.steps.append(&retry);
        }
        if links::is_page(&url) {
            let open = gtk::Button::with_mnemonic("_Open in Browser");
            open.connect_clicked(move |button| {
                let window = button.root().and_downcast::<gtk::Window>();
                gtk::UriLauncher::new(&url).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
            });
            self.notice.steps.append(&open);
        }
        self.notice.announce();
        self.set_stage(trouble.stage);
    }

    fn describe_subtitles(&self) {
        let names: Vec<String> = {
            let preview = self.preview.borrow();
            let chosen = self.subtitles.chosen();
            chosen.iter().filter_map(|&index| preview.subtitles.get(index)).map(subtitle_name).collect()
        };
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let text = match names.len() {
            0 => "None".into(),
            1..4 => listed(&names),
            count => format!("{count} languages"),
        };
        self.subtitles_row.set_subtitle(&glib::markup_escape_text(&text));
    }

    /// There is nothing to add if nobody wants any of the videos.
    pub fn has_nothing_chosen(&self) -> bool {
        self.stage() == Stage::Found
            && !self.preview.borrow().entries.is_empty()
            && self.videos.chosen().is_empty()
    }

    pub fn is_playlist(&self) -> bool {
        self.stage() == Stage::Found && !self.preview.borrow().entries.is_empty()
    }

    /// What was found, with a name for each.
    pub fn requests(&self, options: &AddRequest) -> Vec<(String, AddRequest)> {
        let preview = self.preview.borrow();
        let mut media = self.quality.request();
        let chosen = self.subtitles.chosen();
        media.subtitles = chosen
            .iter()
            .filter_map(|&index| preview.subtitles.get(index))
            .map(|subtitle| subtitle.language.clone())
            .collect();
        if preview.entries.is_empty() {
            let url = if preview.url.is_empty() { self.url.borrow().clone() } else { preview.url.clone() };
            return vec![(preview.title.clone(), AddRequest { url, media: Some(media), ..options.clone() })];
        }
        // Nobody has asked for those that one of the videos may have.
        media.subtitles.extend(self.settings.borrow().subtitles.iter().cloned());
        media.subtitles.sort_unstable();
        media.subtitles.dedup();
        let chosen = self.videos.chosen();
        let entries = chosen.iter().filter_map(|&index| preview.entries.get(index));
        let request = |entry: &ldm_ipc::types::MediaEntry| AddRequest {
            url: entry.url.clone(),
            media: Some(media.clone()),
            folder: Some(preview.title.clone()).filter(|title| !title.trim().is_empty()),
            filename: None,
            ..options.clone()
        };
        entries.map(|entry| (entry.title.clone(), request(entry))).collect()
    }
}

impl Drop for VideoSection {
    fn drop(&mut self) {
        self.end_search();
    }
}

fn plain_row() -> adw::PreferencesRow {
    adw::PreferencesRow::builder().activatable(false).focusable(false).build()
}

fn has_picture(preview: &MediaPreview) -> bool {
    !preview.entries.is_empty() || !preview.qualities.is_empty()
}

fn subtitle_name(subtitle: &Subtitle) -> String {
    if subtitle.name.is_empty() {
        super::language_name(&subtitle.language).to_owned()
    } else {
        subtitle.name.clone()
    }
}

struct Trouble {
    icon: &'static str,
    hint: &'static str,
    is_worth_retrying: bool,
    stage: Stage,
}

impl Trouble {
    fn of(problem: &Problem) -> Self {
        match problem.code {
            Some(error_code::NEEDS_LOGIN) => Self {
                icon: "dialog-password-symbolic",
                hint: "Log in on the site in your browser, and add the video from there.",
                is_worth_retrying: false,
                stage: Stage::Failed,
            },
            Some(error_code::NO_MEDIA) => Self {
                icon: "dialog-information-symbolic",
                hint: "You can still add the address as a file.",
                is_worth_retrying: false,
                stage: Stage::NoVideo,
            },
            _ => Self {
                icon: "dialog-warning-symbolic",
                hint: "",
                is_worth_retrying: true,
                stage: Stage::Failed,
            },
        }
    }
}
