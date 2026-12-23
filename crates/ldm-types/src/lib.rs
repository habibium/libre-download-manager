//! Data model shared by the engine, the IPC layer and every UI.

mod details;
pub mod format;

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub use details::{
    Connection, DownloadDetails, HISTORY_SECONDS, MAP_CELLS, Peer, Source, SourceRole, SourceState, Stats,
    TorrentDetails, TorrentFile, TorrentPreview, Traffic,
};

pub type DownloadId = u64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Http,
    Torrent,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    /// Waiting for a free slot.
    Queued,
    Connecting,
    Downloading,
    /// Every connection failed; waiting out the backoff before trying again.
    Retrying,
    /// Everything has arrived and is being compared with a checksum, or a torrent looks at what is
    /// already on disk.
    Checking,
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
        matches!(self, Self::Connecting | Self::Downloading | Self::Retrying | Self::Checking)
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

/// `Debug` hides cookies and header values; keep it that way.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddRequest {
    /// `http`, `https` or `magnet`. May be empty if `torrent` is there.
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
}

impl Settings {
    pub const MAX_CONNECTIONS: u32 = 32;
    pub const MAX_CONCURRENT: u32 = 20;
    pub const MAX_RETRIES: u32 = 100;
    pub const MAX_SEED_RATIO: u32 = 10_000;
    pub const MAX_GITHUB_PROXIES: usize = 16;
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum EngineEvent {
    Added(DownloadInfo),
    /// State changes arrive at once, plain progress at most four times a second.
    Updated(DownloadInfo),
    Removed(DownloadId),
    Settings(Settings),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Oldest first.
    pub downloads: Vec<DownloadInfo>,
    pub settings: Settings,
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
