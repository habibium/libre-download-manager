//! Fetches videos from web pages with yt-dlp, and yt-dlp with everything it needs.
//!
//! `docs/videos.md` tells how it works and where the programs come from.

mod arguments;
mod catalogue;
mod desk;
mod fetch;
mod install;
#[cfg(target_os = "macos")]
mod mac;
mod page;
mod process;
mod programs;
mod progress;
mod proxy;
mod run;
mod trouble;
mod unpack;
mod version;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ldm_engine::types::{Cookie, MediaTool, MediaTools, ToolOrigin};
use ldm_engine::{
    BoxFuture, MediaClient, MediaContext, MediaError, MediaErrorKind, MediaFound, MediaJob, MediaOutcome,
};
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::desk::Desk;
use crate::install::Installer;
use crate::page::Page;
use crate::process::{Event, Line};
pub use crate::programs::Bundled;
use crate::programs::{Kit, Programs, Tool};
use crate::proxy::{Way, way};
use crate::trouble::{Stage, judge};

/// Each of them needs about 100 MB of memory.
const MAX_INSPECTIONS: usize = 3;

/// How long nothing may happen before a program is given up.
#[derive(Debug, Clone)]
pub struct Patience {
    /// Of a page, before a download.
    pub reading: Duration,
    /// Of a page, altogether, while somebody waits for an answer.
    pub inspecting: Duration,
    pub loading: Duration,
    pub processing: Duration,
    /// For a program that was asked to end.
    pub ending: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            reading: Duration::from_secs(120),
            inspecting: Duration::from_secs(150),
            loading: Duration::from_secs(60),
            processing: Duration::from_secs(300),
            ending: Duration::from_secs(3),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Folders with programs of the user or the system.
    pub search: Vec<PathBuf>,
    /// Used instead of all others.
    pub bundled: Option<Bundled>,
    /// Address of the project whose releases have yt-dlp, and of its daily builds.
    pub releases: String,
    pub nightly: String,
    pub patience: Patience,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            search: programs::search_path(),
            bundled: None,
            releases: catalogue::YT_DLP.to_owned(),
            nightly: catalogue::YT_DLP_NIGHTLY.to_owned(),
            patience: Patience::default(),
        }
    }
}

struct Inner {
    programs: Arc<Programs>,
    installer: Installer,
    inspections: Semaphore,
    patience: Patience,
}

pub struct Client(Arc<Inner>);

impl Client {
    pub fn new(options: Options) -> Self {
        let programs = Arc::new(Programs::new(&options));
        Self(Arc::new(Inner {
            installer: Installer::new(programs.clone(), &options),
            programs,
            inspections: Semaphore::new(MAX_INSPECTIONS),
            patience: options.patience,
        }))
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ldm_media::Client")
    }
}

impl MediaClient for Client {
    fn clean(&self, state: &Path) {
        desk::clean(state);
        let folder = self.0.programs.folder(state);
        install::clean(&folder);
        let _ = self.0.programs.delete(&folder, true);
    }

    fn tools(&self, context: MediaContext) -> BoxFuture<'static, MediaTools> {
        let inner = self.0.clone();
        Box::pin(async move { inner.tools(&context).await })
    }

    fn install(&self, context: MediaContext) -> BoxFuture<'static, Result<(), MediaError>> {
        let inner = self.0.clone();
        Box::pin(async move {
            inner.installer.start(context);
            Ok(())
        })
    }

    fn remove(&self, context: MediaContext) -> BoxFuture<'static, Result<(), MediaError>> {
        let inner = self.0.clone();
        Box::pin(async move {
            let refused = |message: String| MediaError::new(MediaErrorKind::Refused, message);
            match inner.installer.remove(&context).await {
                Ok(true) => Ok(()),
                Ok(false) => {
                    Err(refused("a video is being fetched with these programs right now".to_owned()))
                }
                Err(error) => Err(refused(format!("the programs could not be deleted: {error}"))),
            }
        })
    }

    fn inspect(
        &self,
        url: String,
        cookies: Vec<Cookie>,
        context: MediaContext,
    ) -> BoxFuture<'static, Result<MediaFound, MediaError>> {
        let inner = self.0.clone();
        Box::pin(async move { inner.inspect(&url, &cookies, &context).await })
    }

    fn fetch(&self, job: MediaJob) -> BoxFuture<'static, MediaOutcome> {
        Box::pin(run::fetch(self.0.clone(), job))
    }
}

impl Inner {
    async fn tools(&self, context: &MediaContext) -> MediaTools {
        let kit = self.programs.kit(&context.state).await;
        let (progress, error) = self.installer.status();
        let describe =
            |name: &str, purpose: &str, is_required: bool, tool: Option<&Tool>, note: Option<&str>| {
                let version = tool.map(|tool| tool.version.0.clone()).filter(|version| !version.is_empty());
                MediaTool {
                    name: name.to_owned(),
                    purpose: purpose.to_owned(),
                    is_required,
                    origin: tool.map_or(ToolOrigin::Missing, |tool| tool.origin),
                    version,
                    path: tool.map(|tool| tool.path.clone()),
                    note: note.map(str::to_owned),
                }
            };
        let yt_dlp_note = match (&kit.yt_dlp, &kit.too_old) {
            (None, Some(_)) => Some("Too old for most sites"),
            (Some(_), _) if kit.has_old_yt_dlp() => Some("Old. Some sites may not work with it"),
            _ => None,
        };
        let without = |tool: &Option<Tool>, note| if tool.is_none() { Some(note) } else { None };
        let ffmpeg_note = without(&kit.ffmpeg, "Without it, many videos come in a low quality only");
        let js_note = without(&kit.js, "Without it, YouTube works badly or not at all");
        let js_name = kit.js_runtime.as_ref().map(|runtime| runtime.to_string_lossy().into_owned());
        let js_name = match js_name.as_deref().and_then(|runtime| runtime.split(':').next()) {
            Some("deno") => "Deno",
            Some("node") => "Node.js",
            Some("bun") => "Bun",
            _ => "QuickJS",
        };
        MediaTools {
            is_supported: true,
            is_ready: kit.yt_dlp.is_some(),
            tools: vec![
                describe(
                    "yt-dlp",
                    "Finds and fetches videos",
                    true,
                    kit.yt_dlp.as_ref().or(kit.too_old.as_ref()),
                    yt_dlp_note,
                ),
                describe("FFmpeg", "Joins picture and sound", false, kit.ffmpeg.as_ref(), ffmpeg_note),
                describe(js_name, "Runs the scripts of YouTube", false, kit.js.as_ref(), js_note),
            ],
            download_size: self.installer.download_size(&kit),
            progress,
            error,
        }
    }

    async fn inspect(
        &self,
        url: &str,
        cookies: &[Cookie],
        context: &MediaContext,
    ) -> Result<MediaFound, MediaError> {
        let _place = self.inspections.acquire().await;
        let mut kit = self.programs.kit(&context.state).await;
        if kit.yt_dlp.is_none() {
            return Err(MediaError::new(MediaErrorKind::NeedsTools, "the programs for videos are missing"));
        }
        self.installer.keep_current(context, &kit);
        let way = way(&context.proxy, url).await?;
        let (mut with_cookies, mut is_cured) = (None, false);
        loop {
            let error = match self.read(&kit, url, with_cookies, context, &way).await {
                Ok(found) => return Ok(found),
                Err(error) => error,
            };
            if error.kind == MediaErrorKind::NeedsLogin && with_cookies.is_none() && !cookies.is_empty() {
                with_cookies = Some(cookies);
                continue;
            }
            if error.kind == MediaErrorKind::Outdated && !is_cured && self.installer.cure(context, &kit).await
            {
                is_cured = true;
                kit = self.programs.kit(&context.state).await;
                continue;
            }
            return Err(self.explain(error, &kit, &way));
        }
    }

    async fn read(
        &self,
        kit: &Kit,
        url: &str,
        cookies: Option<&[Cookie]>,
        context: &MediaContext,
        way: &Way,
    ) -> Result<MediaFound, MediaError> {
        let mut page = self.read_page(kit, url, cookies, context, way).await?;
        let mut lists = Vec::new();
        let mut last = None;
        for list in page.inner_lists() {
            match self.read_page(kit, &list, cookies, context, way).await {
                Ok(list) => lists.push(list),
                // A channel need not have any streams, for example.
                Err(error) => last = Some(error),
            }
        }
        match (lists.is_empty(), last) {
            (true, Some(error)) => return Err(error),
            (true, None) => {}
            (false, _) => page.replace_entries(lists),
        }
        page.preview(url, kit.ffmpeg.is_some())
            .ok_or_else(|| MediaError::new(MediaErrorKind::NoMedia, "there is no video on this page"))
    }

    async fn read_page(
        &self,
        kit: &Kit,
        url: &str,
        cookies: Option<&[Cookie]>,
        context: &MediaContext,
        way: &Way,
    ) -> Result<Page, MediaError> {
        let desk =
            Desk::new(&context.state, url, cookies).await.map_err(|error| run::cannot_start(&error))?;
        let call = arguments::inspect(kit, &desk, context, way);
        let mut running = call.start().map_err(|error| run::cannot_start(&error))?;
        let reading = async {
            let (mut answer, mut complaint) = (None, None);
            loop {
                match running.next().await {
                    Event::Line(Line::Out(line)) if line.starts_with('{') => answer = Some(line),
                    Event::Line(Line::Error(line)) => {
                        complaint = line.strip_prefix("ERROR: ").map(str::to_owned).or(complaint);
                    }
                    Event::Line(Line::Dropped) => {
                        return Err(MediaError::new(MediaErrorKind::Refused, "this page holds too much"));
                    }
                    Event::Line(_) => {}
                    Event::Ended(_) => break,
                }
            }
            match (answer, complaint) {
                (Some(answer), complaint) => serde_json::from_str::<Page>(&answer)
                    .map_err(|_: serde_json::Error| judge(&complaint.unwrap_or_default(), Stage::Page)),
                (None, complaint) => Err(judge(&complaint.unwrap_or_default(), Stage::Page)),
            }
        };
        let page = timeout(self.patience.inspecting, reading).await;
        page.unwrap_or_else(|_| {
            Err(MediaError::new(MediaErrorKind::Transient, "yt-dlp has not found anything for minutes"))
        })
    }

    /// Adds what the user can do about it.
    fn explain(&self, error: MediaError, kit: &Kit, way: &Way) -> MediaError {
        let message = match (error.kind, &kit.yt_dlp) {
            (MediaErrorKind::Outdated, Some(tool)) if tool.origin == ToolOrigin::System => {
                format!("{}. A newer version than {} may help", error.message, tool.version.0)
            }
            (MediaErrorKind::Outdated, Some(_)) => {
                format!("{}. A new version usually helps within days", error.message)
            }
            _ if way.has_proxy() && error.message == trouble::SILENCE => {
                "the site or the proxy does not answer".to_owned()
            }
            _ => return error,
        };
        MediaError { message, ..error }
    }
}
