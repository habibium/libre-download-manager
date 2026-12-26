//! The programs that fetch videos: whether they are there, and getting them. Never without being asked.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::{Empty, GetMediaTools, InstallMediaTools, Method, RemoveMediaTools};
use ldm_ipc::types::{MediaTools, format};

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

/// In the place of a video while they are missing.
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
    /// `ready` is called once they are there.
    pub fn new(engine: &Rc<Engine>, ready: impl Fn() + 'static) -> Self {
        let text = wrapped_label("");
        let error = wrapped_label("");
        error.add_css_class("error");
        let progress = gtk::ProgressBar::new();
        progress.update_property(&[gtk::accessible::Property::Label("Getting the programs for videos")]);
        let get = gtk::Button::builder()
            .label("_Get Them")
            .use_underline(true)
            .halign(gtk::Align::Start)
            .css_classes(["suggested-action"])
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .margin_top(15)
            .margin_bottom(15)
            .margin_start(15)
            .margin_end(15)
            .build();
        root.append(&text);
        root.append(&error);
        root.append(&progress);
        root.append(&get);
        let views = Views { text, error, progress, get: get.clone() };
        let last_error = RefCell::new(None);
        let programs = Programs::new(engine, move |tools| {
            views.show(tools);
            if tools.error.is_some() && *last_error.borrow() != tools.error {
                let error = &views.error;
                error.announce(&error.text(), gtk::AccessibleAnnouncementPriority::High);
            }
            last_error.replace(tools.error.clone());
            if tools.is_ready && tools.progress.is_none() {
                ready();
            }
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

impl Views {
    fn show(&self, tools: &MediaTools) {
        let is_getting = tools.progress.is_some();
        set_text(&self.text, &if is_getting { "Getting the programs for videos…".into() } else { needs(tools) });
        set_text(&self.error, &capitalized(tools.error.as_deref().unwrap_or_default()));
        self.error.set_visible(tools.error.is_some() && !is_getting);
        self.progress.set_visible(is_getting);
        set_fraction(&self.progress, tools.progress.unwrap_or(0.0));
        self.get.set_visible(tools.is_supported && !tools.is_ready && !is_getting);
        let label = match (tools.error.is_some(), missing(tools).len()) {
            (true, _) => "_Try Again",
            (_, 1) => "_Get It",
            _ => "_Get Them",
        };
        if self.get.label().as_deref() != Some(label) {
            self.get.set_label(label);
        }
    }
}

fn missing(tools: &MediaTools) -> Vec<&str> {
    let missing = tools.tools.iter().filter(|tool| tool.is_required && tool.path.is_none());
    missing.filter(|tool| tool.version.is_none()).map(|tool| tool.name.as_str()).collect()
}

/// "Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub (72 MB)."
pub fn needs(tools: &MediaTools) -> String {
    if !tools.is_supported {
        return "Videos of web pages cannot be fetched on this computer.".into();
    }
    let names = match missing(tools) {
        names if names.is_empty() => vec!["yt-dlp", "FFmpeg"],
        names => names,
    };
    let origin = match names.len() {
        1 => "It is free and comes from its project on GitHub",
        2 => "Both are free and come from their projects on GitHub",
        _ => "All are free and come from their projects on GitHub",
    };
    let size = match tools.download_size {
        0 => String::new(),
        size => format!(" ({})", unbreakable(&format::size(size))),
    };
    format!("Videos need {}. {origin}{size}.", listed(&names))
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
    use ldm_ipc::types::MediaTool;

    use super::*;

    #[test]
    fn what_is_missing_is_named_with_its_size() {
        let tool = |name: &str, is_required, version: Option<&str>| MediaTool {
            name: name.into(),
            is_required,
            version: version.map(Into::into),
            ..MediaTool::default()
        };
        let mut tools = MediaTools {
            is_supported: true,
            tools: vec![tool("yt-dlp", true, None), tool("FFmpeg", true, None), tool("QuickJS", false, None)],
            download_size: 72_000_000,
            ..MediaTools::default()
        };
        assert_eq!(
            needs(&tools),
            "Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub \
             (72.0\u{a0}MB)."
        );
        tools.tools[1].version = Some("8.1".into());
        tools.download_size = 0;
        assert_eq!(needs(&tools), "Videos need yt-dlp. It is free and comes from its project on GitHub.");
        tools.is_supported = false;
        assert!(needs(&tools).contains("cannot be fetched"));
    }

    #[test]
    fn names_are_listed_as_people_do() {
        assert_eq!(listed(&["a", "b", "c"]), "a, b and c");
        assert_eq!(listed(&[]), "");
    }
}
