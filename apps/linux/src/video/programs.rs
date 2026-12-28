//! The programs that fetch videos: whether they are there, and getting them. Never without being asked.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::{Empty, GetMediaTools, InstallMediaTools, Method, RemoveMediaTools};
use ldm_ipc::types::{MediaTool, MediaTools, ToolOrigin, format};

use crate::engine::Engine;
use crate::widgets::{capitalized, set_fraction, set_text, unbreakable, wrapped_label};

const POLL: Duration = Duration::from_secs(1);

/// What the engine knows of them, followed while something changes.
pub struct Programs {
    engine: Rc<Engine>,
    changed: Box<dyn Fn(&MediaTools)>,
    is_watched: Cell<bool>,
}

impl Programs {
    pub fn new(engine: &Rc<Engine>, changed: impl Fn(&MediaTools) + 'static) -> Rc<Self> {
        Rc::new(Self { engine: engine.clone(), changed: Box::new(changed), is_watched: Cell::default() })
    }

    pub fn look(self: &Rc<Self>) {
        self.run::<GetMediaTools>();
    }

    /// Also fetches newer ones.
    pub fn install(self: &Rc<Self>) {
        self.run::<InstallMediaTools>();
    }

    pub fn remove(self: &Rc<Self>) {
        self.run::<RemoveMediaTools>();
    }

    fn run<M>(self: &Rc<Self>)
    where
        M: Method<Params = Empty, Output = MediaTools> + 'static,
    {
        let weak = Rc::downgrade(self);
        let engine = self.engine.clone();
        glib::spawn_future_local(async move {
            let answer = engine.ask::<M>(Empty {}).await;
            let Some(programs) = weak.upgrade() else { return };
            let tools = answer.unwrap_or_else(|message| MediaTools {
                // Something is possible, only not this.
                is_supported: true,
                error: Some(message),
                ..MediaTools::default()
            });
            programs.show(&tools);
        });
    }

    fn show(self: &Rc<Self>, tools: &MediaTools) {
        (self.changed)(tools);
        if tools.progress.is_none() || self.is_watched.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        let engine = self.engine.clone();
        glib::spawn_future_local(async move {
            loop {
                glib::timeout_future(POLL).await;
                if weak.strong_count() == 0 {
                    return;
                }
                let answer = engine.ask::<GetMediaTools>(Empty {}).await;
                let Some(programs) = weak.upgrade() else { return };
                let Ok(tools) = answer else { continue };
                (programs.changed)(&tools);
                if tools.progress.is_none() {
                    return programs.is_watched.set(false);
                }
            }
        });
    }
}

/// How things stand with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// No videos without them.
    Missing,
    /// Videos work, but not as well as they could.
    Incomplete,
    Complete,
    /// Some have come that were missing before.
    Arrived,
}

/// Says that some are missing, and gets them.
pub struct ProgramsCard {
    pub root: gtk::Box,
    programs: Rc<Programs>,
}

struct Views {
    text: gtk::Label,
    error: gtk::Label,
    progress: gtk::ProgressBar,
    get: gtk::Button,
}

impl ProgramsCard {
    pub fn new(engine: &Rc<Engine>, changed: impl Fn(Standing) + 'static) -> Self {
        let text = wrapped_label("");
        let error = wrapped_label("");
        error.add_css_class("error");
        let progress = gtk::ProgressBar::new();
        progress.update_property(&[gtk::accessible::Property::Label("Getting the programs for videos")]);
        let get = gtk::Button::builder().use_underline(true).halign(gtk::Align::Start).build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .css_classes(["notice"])
            .build();
        root.append(&text);
        root.append(&error);
        root.append(&progress);
        root.append(&get);
        let views = Views { text, error, progress, get: get.clone() };
        let last_error = RefCell::new(None);
        let missing_before = Cell::new(None);
        let programs = Programs::new(engine, move |tools| {
            views.show(tools);
            if tools.error.is_some() && *last_error.borrow() != tools.error {
                let error = &views.error;
                error.announce(&error.text(), gtk::AccessibleAnnouncementPriority::High);
            }
            last_error.replace(tools.error.clone());
            changed(standing(tools, &missing_before));
        });
        get.connect_clicked(glib::clone!(
            #[strong]
            programs,
            move |_| programs.install()
        ));
        Self { root, programs }
    }

    pub fn look(&self) {
        self.programs.look();
    }
}

fn standing(tools: &MediaTools, missing_before: &Cell<Option<usize>>) -> Standing {
    let missing = missing(tools).len();
    let is_getting = tools.progress.is_some();
    let before = if is_getting { missing_before.get() } else { missing_before.replace(Some(missing)) };
    if !tools.is_ready {
        Standing::Missing
    } else if !is_getting && before.is_some_and(|before| missing < before) {
        Standing::Arrived
    } else if tools.is_supported && missing > 0 && (is_getting || tools.download_size > 0) {
        Standing::Incomplete
    } else {
        Standing::Complete
    }
}

impl Views {
    fn show(&self, tools: &MediaTools) {
        let is_getting = tools.progress.is_some();
        set_text(
            &self.text,
            &match (is_getting, tools.is_ready) {
                (true, _) => "Getting the programs for videos…".into(),
                (_, true) => improvement(tools),
                _ => needs(tools),
            },
        );
        set_text(&self.error, &capitalized(tools.error.as_deref().unwrap_or_default()));
        self.error.set_visible(tools.error.is_some() && !is_getting);
        self.progress.set_visible(is_getting);
        set_fraction(&self.progress, tools.progress.unwrap_or(0.0));
        self.get.set_visible(tools.is_supported && !is_getting);
        let label = match (tools.error.is_some(), missing(tools).len()) {
            (true, _) => "_Try Again",
            (_, 1) => "_Get It",
            _ => "_Get Them",
        };
        if self.get.label().as_deref() != Some(label) {
            self.get.set_label(label);
        }
        // What only makes it better must not outdo the button that adds the video.
        if tools.is_ready {
            self.get.remove_css_class("suggested-action");
        } else {
            self.get.add_css_class("suggested-action");
        }
    }
}

fn missing(tools: &MediaTools) -> Vec<&MediaTool> {
    tools.tools.iter().filter(|tool| tool.origin == ToolOrigin::Missing).collect()
}

fn size(tools: &MediaTools) -> String {
    match tools.download_size {
        0 => String::new(),
        size => format!(" ({})", unbreakable(&format::size(size))),
    }
}

/// "Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub (72 MB)."
fn needs(tools: &MediaTools) -> String {
    if !tools.is_supported {
        return "Videos of web pages cannot be fetched on this computer.".into();
    }
    let missing: Vec<&str> = missing(tools).iter().map(|tool| tool.name.as_str()).collect();
    let (names, origin) = match missing.len() {
        0 => ("programs that are missing".into(), "They are free and come from their projects on GitHub"),
        1 => (listed(&missing), "It is free and comes from its project on GitHub"),
        2 => (listed(&missing), "Both are free and come from their projects on GitHub"),
        _ => (listed(&missing), "All are free and come from their projects on GitHub"),
    };
    format!("Videos need {names}. {origin}{}.", size(tools))
}

/// "FFmpeg is missing. Without it, many videos come in a low quality only (38 MB)."
fn improvement(tools: &MediaTools) -> String {
    let missing = missing(tools);
    let names: Vec<&str> = missing.iter().map(|tool| tool.name.as_str()).collect();
    let verb = if names.len() == 1 { "is" } else { "are" };
    let reason = missing.iter().find_map(|tool| tool.note.as_deref()).unwrap_or("Some videos need this");
    format!("{} {verb} missing. {}{}.", listed(&names), reason.trim_end_matches('.'), size(tools))
}

/// "yt-dlp", "yt-dlp and FFmpeg", "yt-dlp, FFmpeg and QuickJS"
pub fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [name] => (*name).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(present: &[&str]) -> MediaTools {
        let tool = |name: &str, note: &str| {
            let is_there = present.contains(&name);
            MediaTool {
                name: name.into(),
                origin: if is_there { ToolOrigin::System } else { ToolOrigin::Missing },
                note: Some(note.to_owned()).filter(|note| !is_there && !note.is_empty()),
                ..MediaTool::default()
            }
        };
        MediaTools {
            is_supported: true,
            is_ready: present.contains(&"yt-dlp"),
            tools: vec![
                tool("yt-dlp", ""),
                tool("FFmpeg", "Without it, many videos come in a low quality only"),
            ],
            download_size: 72_000_000,
            ..MediaTools::default()
        }
    }

    #[test]
    fn what_is_missing_is_named_with_its_size() {
        assert_eq!(
            needs(&tools(&[])),
            "Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub \
             (72.0\u{a0}MB)."
        );
        let mut one = tools(&["FFmpeg"]);
        one.download_size = 0;
        assert_eq!(needs(&one), "Videos need yt-dlp. It is free and comes from its project on GitHub.");
        assert_eq!(
            improvement(&tools(&["yt-dlp"])),
            "FFmpeg is missing. Without it, many videos come in a low quality only (72.0\u{a0}MB)."
        );
        assert!(needs(&MediaTools::default()).contains("cannot be fetched"));
    }

    #[test]
    fn the_video_is_looked_at_again_when_something_has_come() {
        let before = Cell::new(None);
        let mut getting = tools(&[]);
        getting.progress = Some(0.5);
        assert_eq!(standing(&tools(&[]), &before), Standing::Missing);
        assert_eq!(standing(&getting, &before), Standing::Missing);
        assert_eq!(standing(&tools(&["yt-dlp"]), &before), Standing::Arrived);
        assert_eq!(standing(&tools(&["yt-dlp"]), &before), Standing::Incomplete);
        assert_eq!(standing(&tools(&["yt-dlp", "FFmpeg"]), &before), Standing::Arrived);
        assert_eq!(standing(&tools(&["yt-dlp", "FFmpeg"]), &before), Standing::Complete);
    }

    #[test]
    fn names_are_listed_as_people_do() {
        assert_eq!(listed(&["a", "b", "c"]), "a, b and c");
        assert_eq!(listed(&[]), "");
    }
}
