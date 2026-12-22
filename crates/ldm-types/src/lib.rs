//! Data model shared by the engine, the IPC layer and every UI.

pub mod format;

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub type DownloadId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    /// Waiting for a free slot.
    Queued,
    Connecting,
    Downloading,
    /// Every connection failed; waiting out the backoff before trying again.
    Retrying,
    Paused,
    Completed,
    Failed,
    /// Stopped by the user and partial data deleted. Resuming starts from zero.
    Cancelled,
}

impl DownloadState {
    /// Occupies one of the `max_concurrent` slots.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Connecting | Self::Downloading | Self::Retrying)
    }

    pub fn is_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    pub fn can_pause(self) -> bool {
        self.is_active() || self == Self::Queued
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
            None if self.state == DownloadState::Completed => Some(1.0),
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
    /// The non-empty parts that matter in the current state, joined with " · "
    pub summary: String,
}

/// `Debug` hides cookies and header values; keep it that way.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddRequest {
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
}

impl Settings {
    pub const MAX_CONNECTIONS: u32 = 32;
    pub const MAX_CONCURRENT: u32 = 20;
    pub const MAX_RETRIES: u32 = 100;
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            download_dir: PathBuf::new(),
            connections: 8,
            max_concurrent: 3,
            speed_limit: 0,
            max_retries: 8,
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
