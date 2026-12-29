//! The replaceable layer for videos on web pages, as [`crate::TorrentClient`] is for torrents.
//!
//! The engine keeps the list, the queue, names, limits and state. A client reads pages and fetches one
//! video at a time into a folder of its own. Its error texts are shown to the user.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ldm_types::{Cookie, MediaPreview, MediaRequest, MediaTools, ProxySettings};
use tokio::sync::watch;

use crate::transport::{BoxFuture, Transport};

/// All futures need a Tokio runtime, and end what they have started when they are dropped.
pub trait MediaClient: fmt::Debug + Send + Sync + 'static {
    /// Deletes what an engine has left behind that was killed. Before anything else, and only by the
    /// engine that owns `state`. Blocks.
    fn clean(&self, state: &Path);

    fn tools(&self, context: MediaContext) -> BoxFuture<'static, MediaTools>;

    /// Fetches what is missing or old, in the background. The user has agreed to that.
    fn install(&self, context: MediaContext) -> BoxFuture<'static, Result<(), MediaError>>;

    /// Deletes what `install` has fetched, and ends it if it is still running.
    fn remove(&self, context: MediaContext) -> BoxFuture<'static, Result<(), MediaError>>;

    /// `cookies` are for a second attempt, if the site refuses without them.
    fn inspect(
        &self,
        url: String,
        cookies: Vec<Cookie>,
        context: MediaContext,
    ) -> BoxFuture<'static, Result<MediaFound, MediaError>>;

    /// One attempt. Goes on with what is in the folder. Has to be polled to the end after `stop`.
    fn fetch(&self, job: MediaJob) -> BoxFuture<'static, MediaOutcome>;
}

#[derive(Clone)]
pub struct MediaContext {
    pub transport: Arc<dyn Transport>,
    pub proxy: ProxySettings,
    /// Private folder of the engine.
    pub state: PathBuf,
    /// `MediaSettings::update_tools`
    pub updates: bool,
}

/// `Debug` is missing because of the cookies.
pub struct MediaJob {
    pub url: String,
    pub request: MediaRequest,
    /// The site has refused without them before.
    pub needs_cookies: bool,
    /// [`MediaFacts::formats`] of what is in the folder.
    pub formats: Option<String>,
    /// A live stream whose recording was cut off. Nothing more is fetched, only made a file of.
    pub was_live: bool,
    /// Exists, and belongs to this download alone.
    pub folder: PathBuf,
    pub connections: u32,
    /// Bytes per second; `0` means unlimited.
    pub speed_limit: watch::Receiver<u64>,
    pub host: Arc<dyn MediaHost>,
    pub context: MediaContext,
    pub stop: watch::Receiver<bool>,
}

/// The engine's side of a running job. Every call has to return quickly.
pub trait MediaHost: Send + Sync + 'static {
    fn enter(&self, phase: MediaPhase);

    /// The page has been read. Comes again with every attempt.
    fn found(&self, facts: MediaFacts);

    fn needs_cookies(&self);

    fn progress(&self, progress: MediaProgress);

    /// After `stop`: whether a live stream is to become a file, rather than be thrown away.
    fn keeps_recording(&self) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaPhase {
    /// Of the page.
    Reading,
    Downloading,
    /// With what the user reads meanwhile, such as "Joining picture and sound".
    Processing(&'static str),
}

/// Written by strangers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaFacts {
    pub title: String,
    pub author: String,
    pub site: String,
    pub duration: Option<u64>,
    /// `MediaDetails::quality`
    pub quality: String,
    pub is_live: bool,
    /// Which of the site's formats were chosen. Partial data of others is useless.
    pub formats: String,
    /// What the file will probably end in, without a dot.
    pub extension: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaProgress {
    /// Bytes that have arrived during this attempt. Never decreases.
    pub received: u64,
    /// Of picture and sound together, with what earlier attempts have fetched.
    pub downloaded: u64,
    pub total: Option<u64>,
    pub connections: u32,
}

pub enum MediaOutcome {
    /// A file in the folder of the job.
    Complete(PathBuf),
    Stopped,
    Failed(MediaError),
}

/// What a page offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaFound {
    /// Without the thumbnail.
    pub preview: MediaPreview,
    /// Where to get it, the best first.
    pub thumbnails: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaError {
    pub kind: MediaErrorKind,
    /// Fit for the user.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaErrorKind {
    /// The programs are not there.
    NeedsTools,
    /// Nothing on the page that could be fetched.
    NoMedia,
    NeedsLogin,
    /// Trying again does not help.
    Refused,
    /// The program does not understand the site any more.
    Outdated,
    /// Worth another attempt.
    Transient,
    /// Everything has arrived, but no file could be made of it.
    Processing,
    /// With the words of [`crate::files::disk_error`].
    Disk,
}

impl MediaError {
    pub fn new(kind: MediaErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

impl fmt::Display for MediaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MediaError {}
