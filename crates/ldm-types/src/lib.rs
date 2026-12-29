//! Data model shared by the engine, the IPC layer and every UI.

mod details;
pub mod format;
mod media;
mod planning;

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use details::{
    Connection, DownloadDetails, HISTORY_SECONDS, MAP_CELLS, Peer, Source, SourceRole, SourceState, Stats,
    TorrentDetails, TorrentFile, TorrentPreview, Traffic,
};
pub use media::{
    Cookie, MediaDetails, MediaEntry, MediaFormat, MediaPreview, MediaQuality, MediaRequest, MediaSettings,
    MediaTool, MediaTools, Subtitle, ToolOrigin,
};
pub use planning::{
    Category, EngineStatus, Link, LinkKind, Login, PageLinks, ProxyMode, ProxySettings, QueueMove,
    TimeWindow, WhenDone,
};

pub type DownloadId = u64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A file from a web or FTP server.
    #[default]
    Http,
    Torrent,
    /// A video or sound from a web page.
    Media,
}

/// Higher ones leave the queue first, may take the place of a lower one that can be resumed, and
/// get the larger part of a limited speed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Low,
    #[default]
    Normal,
    High,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    /// Waiting for a free slot.
    #[default]
    Queued,
    Connecting,
    Downloading,
    /// Every connection failed; waiting out the backoff before trying again.
    Retrying,
    /// Everything has arrived and is being compared with a checksum, or a torrent looks at what is
    /// already on disk.
    Checking,
    /// Everything has arrived; picture and sound are being joined, or an archive unpacked.
    Processing,
    Paused,
    /// A complete torrent that is still sent to others. Pausing ends that.
    Seeding,
    Completed,
    Failed,
    /// Stopped by the user and partial data deleted. Resuming starts from zero.
    Cancelled,
}

impl DownloadState {
    /// Occupies one of the `max_concurrent` slots.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Connecting | Self::Downloading | Self::Retrying | Self::Checking | Self::Processing
        )
    }

    pub fn is_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// The complete file is at its place.
    pub fn has_file(self) -> bool {
        matches!(self, Self::Seeding | Self::Completed)
    }

    pub fn can_pause(self) -> bool {
        self.is_active() || matches!(self, Self::Queued | Self::Seeding)
    }

    pub fn can_resume(self) -> bool {
        matches!(self, Self::Paused | Self::Failed | Self::Cancelled)
    }

    pub fn can_cancel(self) -> bool {
        self.is_active() || matches!(self, Self::Queued | Self::Paused | Self::Failed)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DownloadInfo {
    pub id: DownloadId,
    pub url: String,
    /// Final file name. May change until the first response has arrived.
    pub filename: String,
    pub directory: PathBuf,
    pub state: DownloadState,
    /// `None` when the server did not announce a length.
    pub total: Option<u64>,
    /// While a large file is being checked, how much of it is compared.
    pub downloaded: u64,
    /// Bytes per second, smoothed.
    pub speed: u64,
    pub eta_seconds: Option<u64>,
    /// Open connections right now.
    pub connections: u32,
    /// `None` until the server has answered once.
    pub resumable: Option<bool>,
    /// Bytes per second; `0` means unlimited.
    pub speed_limit: u64,
    pub error: Option<String>,
    /// Unix seconds.
    pub created_at: u64,
    pub finished_at: Option<u64>,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub priority: Priority,
    /// Servers, mirrors or peers that are sending right now.
    #[serde(default)]
    pub sources: u32,
    /// Torrents only, over their whole life.
    #[serde(default)]
    pub uploaded: u64,
    #[serde(default)]
    pub upload_speed: u64,
    /// The file was compared with a published checksum, or with that of a torrent.
    #[serde(default)]
    pub verified: bool,
    /// [`Category::id`]
    #[serde(default)]
    pub category: Option<String>,
    /// Queued, but not before this time (Unix seconds).
    #[serde(default)]
    pub start_at: Option<u64>,
    /// The page on which the link was, for getting a new one.
    #[serde(default)]
    pub page: Option<String>,
    /// Failed because the address does not work any more. `download.renew` helps.
    #[serde(default)]
    pub needs_new_link: bool,
    /// The next matching download from the browser gives it a new address.
    #[serde(default)]
    pub awaits_link: bool,
    /// The finished file is a web page, although the address did not look like one.
    #[serde(default)]
    pub is_page: bool,
    /// Folder with the content of the finished archive.
    #[serde(default)]
    pub unpacked: Option<PathBuf>,
    pub text: DisplayText,
}

impl DownloadInfo {
    pub fn path(&self) -> PathBuf {
        self.directory.join(&self.filename)
    }

    /// `0.0..=1.0`, or `None` when the length is unknown.
    pub fn fraction(&self) -> Option<f64> {
        match self.total {
            Some(0) => Some(1.0),
            Some(total) => Some((self.downloaded as f64 / total as f64).min(1.0)),
            None if self.state.has_file() => Some(1.0),
            None => None,
        }
    }
}

/// Ready-to-show strings, so that no UI needs its own formatting rules.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayText {
    /// "Downloading", "Paused", "Failed: server returned 404 Not Found"
    pub status: String,
    /// "12.4 MB of 80.1 MB", or "12.4 MB" when the length is unknown
    pub size: String,
    /// "3.2 MB/s", empty when not transferring
    pub speed: String,
    /// "2 min 10 s left", empty when unknown
    pub eta: String,
    /// "120 kB/s", empty when nothing is sent
    #[serde(default)]
    pub upload: String,
    /// The non-empty parts that matter in the current state, joined with " · "
    pub summary: String,
}

/// Whether to add what is in the list already.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IfKnown {
    /// As a second download with another name.
    #[default]
    Add,
    /// Refuse, so that the client can ask.
    Refuse,
}

/// `Debug` hides cookies and header values; keep it that way.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddRequest {
    /// `http`, `https`, `ftp`, `ftps` or `magnet`. May be empty if `torrent` is there.
    pub url: String,
    /// Defaults to `Settings::download_dir`.
    pub directory: Option<PathBuf>,
    /// Untrusted suggestion; the engine sanitises it and never overwrites.
    pub filename: Option<String>,
    /// Extra request headers.
    pub headers: Vec<(String, String)>,
    /// Value of the `Cookie` header. Only ever sent to the origin of `url`.
    pub cookies: Option<String>,
    pub referrer: Option<String>,
    pub user_agent: Option<String>,
    /// Overrides `Settings::connections`.
    pub connections: Option<u32>,
    /// Bytes per second; `0` means unlimited.
    pub speed_limit: u64,
    pub start_paused: bool,
    /// Contact the server first and reject the request if it does not hand out
    /// the file. Browsers use this before giving up their own copy.
    pub verify: bool,
    /// With `verify`, also reject when the server announces another length or none.
    pub expected_size: Option<u64>,
    pub priority: Priority,
    /// `sha256:` and the hash in hexadecimal or Base64; also `sha1:`, `sha512:` and `md5:`.
    pub checksum: Option<String>,
    /// Other addresses of the same file, up to 32. They get neither cookies nor extra headers.
    pub mirrors: Vec<String>,
    /// Content of a `.torrent` file in Base64.
    pub torrent: Option<String>,
    /// Which files of a torrent to fetch, by index. All if missing.
    pub files: Option<Vec<u32>>,
    /// Look for a video or sound on the page at `url`. `cookies` and `headers` are not used then.
    pub media: Option<MediaRequest>,
    /// Untrusted name of a folder below the download folder, for what belongs together.
    pub folder: Option<String>,
    /// [`Category::id`], if not by the name of the file.
    pub category: Option<String>,
    /// Not before this time (Unix seconds).
    pub start_at: Option<u64>,
    /// Overrides `Settings::unpack`.
    pub unpack: Option<bool>,
    pub if_known: IfKnown,
}

impl AddRequest {
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into(), ..Self::default() }
    }
}

impl fmt::Debug for AddRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let header_names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("AddRequest")
            .field("url", &self.url)
            .field("directory", &self.directory)
            .field("filename", &self.filename)
            .field("header_names", &header_names)
            .field("has_cookies", &self.cookies.is_some())
            .field("connections", &self.connections)
            .field("speed_limit", &self.speed_limit)
            .field("start_paused", &self.start_paused)
            .field("verify", &self.verify)
            .field("expected_size", &self.expected_size)
            .field("priority", &self.priority)
            .field("checksum", &self.checksum)
            .field("mirrors", &self.mirrors)
            .field("files", &self.files)
            .field("media", &self.media)
            .field("folder", &self.folder)
            .field("start_at", &self.start_at)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    /// Connections per download, `1..=MAX_CONNECTIONS`.
    pub connections: u32,
    /// Downloads running at the same time, `1..=MAX_CONCURRENT`.
    pub max_concurrent: u32,
    /// Bytes per second across all downloads; `0` means unlimited.
    pub speed_limit: u64,
    /// Attempts without any progress before a download is marked as failed.
    pub max_retries: u32,
    /// Fetch parts of a file from its mirrors as well: those the server announces and, for release
    /// files of GitHub, `github_proxies`. Only for files with a published checksum.
    pub use_mirrors: bool,
    /// Services that pass on public files of GitHub, such as `https://gh-proxy.com`.
    pub github_proxies: Vec<String>,
    /// Bytes per second that torrents may send; `0` means unlimited.
    pub upload_limit: u64,
    /// When a complete torrent stops being sent to others, in percent of its size; `0` is at once.
    pub seed_ratio: u32,
    /// Port for incoming torrent connections; `0` picks one.
    pub torrent_port: u16,
    /// Ask the router to let incoming torrent connections through.
    pub torrent_upnp: bool,
    /// Also ask the trackers in `tracker_lists` about public torrents.
    pub extra_trackers: bool,
    /// Addresses of lists with one tracker per line, fetched once a day.
    pub tracker_lists: Vec<String>,
    pub proxy: ProxySettings,
    pub categories: Vec<Category>,
    /// Put files into the folder of their category, unless a request names another folder.
    pub sort_into_folders: bool,
    /// Unpack finished archives into a folder next to them.
    pub unpack: bool,
    pub delete_unpacked: bool,
    /// Outside of these hours, downloads wait.
    pub download_hours: TimeWindow,
    /// In these hours, `slow_limit` takes the place of `speed_limit`.
    pub slow_hours: TimeWindow,
    /// The same right now, whatever the hour.
    pub slow_now: bool,
    /// Bytes per second.
    pub slow_limit: u64,
    /// Computers only: no sleep while something is running.
    pub keep_awake: bool,
    /// Computers only: start the engine when the user logs in, so that unfinished and planned downloads go on.
    pub start_at_login: bool,
    /// Computers only: program to start after each download, followed by its arguments. `{file}` in them
    /// stands for the finished file. Empty for none.
    pub run_after: Vec<String>,
    pub media: MediaSettings,
}

impl Settings {
    pub const MAX_CONNECTIONS: u32 = 32;
    pub const MAX_CONCURRENT: u32 = 20;
    pub const MAX_RETRIES: u32 = 100;
    pub const MAX_SEED_RATIO: u32 = 10_000;
    pub const MAX_GITHUB_PROXIES: usize = 16;
    pub const MAX_TRACKER_LISTS: usize = 16;
    pub const MAX_CATEGORIES: usize = 50;
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            download_dir: PathBuf::new(),
            connections: 8,
            max_concurrent: 3,
            speed_limit: 0,
            max_retries: 8,
            use_mirrors: true,
            github_proxies: ["https://gh-proxy.com", "https://gh-proxy.org", "https://ghfast.top"]
                .map(str::to_owned)
                .into(),
            upload_limit: 0,
            seed_ratio: 100,
            torrent_port: 0,
            torrent_upnp: false,
            extra_trackers: false,
            tracker_lists: vec![
                "https://raw.githubusercontent.com/ngosang/trackerslist/master/trackers_best.txt".to_owned(),
            ],
            proxy: ProxySettings::default(),
            categories: Category::defaults(),
            sort_into_folders: false,
            unpack: false,
            delete_unpacked: false,
            download_hours: TimeWindow::default(),
            slow_hours: TimeWindow { from: 9 * 60, to: 17 * 60, ..TimeWindow::default() },
            slow_now: false,
            slow_limit: 1_000_000,
            keep_awake: true,
            start_at_login: false,
            run_after: Vec::new(),
            media: MediaSettings::default(),
        }
    }
}

/// Fields left as `None` stay unchanged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_dir: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connections: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_limit: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_retries: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_mirrors: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub github_proxies: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_limit: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed_ratio: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torrent_port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torrent_upnp: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_trackers: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracker_lists: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxySettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<Category>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort_into_folders: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unpack: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delete_unpacked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_hours: Option<TimeWindow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slow_hours: Option<TimeWindow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slow_now: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slow_limit: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_awake: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_at_login: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_after: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaSettings>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum EngineEvent {
    Added(DownloadInfo),
    /// State changes arrive at once, plain progress at most four times a second.
    Updated(DownloadInfo),
    Removed(DownloadId),
    Settings(Settings),
    Status(EngineStatus),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Oldest first.
    pub downloads: Vec<DownloadInfo>,
    pub settings: Settings,
    #[serde(default)]
    pub status: EngineStatus,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_hides_credentials() {
        let request = AddRequest {
            cookies: Some("session=topsecret".into()),
            headers: vec![("Authorization".into(), "Bearer topsecret".into())],
            ..AddRequest::new("https://example.com/a")
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("topsecret"), "{debug}");
        assert!(debug.contains("Authorization"));
    }

    #[test]
    fn add_request_needs_only_a_url() {
        let request: AddRequest = serde_json::from_str(r#"{"url":"https://example.com/a"}"#).unwrap();
        assert_eq!(request, AddRequest::new("https://example.com/a"));
    }
}
