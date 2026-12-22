use ldm_engine::types::{self as engine};
use ldm_engine::{self as core};

#[derive(uniffi::Record)]
pub struct Config {
    /// Must be private to the app.
    pub state_dir: String,
    /// Used until the user picks another folder.
    pub default_download_dir: String,
    /// The app's own folder on systems that move it with every update, as iOS
    /// does. Download folders inside are then found again.
    #[uniffi(default)]
    pub home: Option<String>,
    /// Opens as after `hold`, for an app that starts without a network.
    #[uniffi(default)]
    pub held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DownloadState {
    Queued,
    Connecting,
    Downloading,
    Retrying,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl From<engine::DownloadState> for DownloadState {
    fn from(state: engine::DownloadState) -> Self {
        match state {
            engine::DownloadState::Queued => Self::Queued,
            engine::DownloadState::Connecting => Self::Connecting,
            engine::DownloadState::Downloading => Self::Downloading,
            engine::DownloadState::Retrying => Self::Retrying,
            engine::DownloadState::Paused => Self::Paused,
            engine::DownloadState::Completed => Self::Completed,
            engine::DownloadState::Failed => Self::Failed,
            engine::DownloadState::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Download {
    pub id: u64,
    pub url: String,
    /// May change until the first answer has arrived.
    pub filename: String,
    pub directory: String,
    /// Exists once the download is completed.
    pub path: String,
    pub state: DownloadState,
    pub can_pause: bool,
    /// Also true for failed and cancelled downloads, which then start again.
    pub can_resume: bool,
    pub can_cancel: bool,
    /// Unknown if the server did not announce a length.
    pub total: Option<u64>,
    pub downloaded: u64,
    /// From 0 to 1, or unknown.
    pub fraction: Option<f64>,
    /// Bytes per second.
    pub speed: u64,
    pub eta_seconds: Option<u64>,
    pub connections: u32,
    /// Unknown until the server has answered once.
    pub resumable: Option<bool>,
    /// Bytes per second; `0` means unlimited.
    pub speed_limit: u64,
    pub error: Option<String>,
    /// Unix seconds.
    pub created_at: u64,
    pub finished_at: Option<u64>,
    /// Ready to show: "Paused", "Failed: the server answered 404 Not Found".
    pub status_text: String,
    /// "12.4 MB of 80.1 MB"
    pub size_text: String,
    /// "3.2 MB/s", empty when not transferring
    pub speed_text: String,
    /// "2 min 10 s left", empty when unknown
    pub eta_text: String,
    /// What matters in the current state, joined with " · "
    pub summary: String,
}

impl From<engine::DownloadInfo> for Download {
    fn from(info: engine::DownloadInfo) -> Self {
        Self {
            path: info.path().to_string_lossy().into_owned(),
            fraction: info.fraction(),
            can_pause: info.state.can_pause(),
            can_resume: info.state.can_resume(),
            can_cancel: info.state.can_cancel(),
            id: info.id,
            url: info.url,
            filename: info.filename,
            directory: info.directory.to_string_lossy().into_owned(),
            state: info.state.into(),
            total: info.total,
            downloaded: info.downloaded,
            speed: info.speed,
            eta_seconds: info.eta_seconds,
            connections: info.connections,
            resumable: info.resumable,
            speed_limit: info.speed_limit,
            error: info.error,
            created_at: info.created_at,
            finished_at: info.finished_at,
            status_text: info.text.status,
            size_text: info.text.size,
            speed_text: info.text.speed,
            eta_text: info.text.eta,
            summary: info.text.summary,
        }
    }
}

/// No `Debug`: headers may hold credentials.
#[derive(Clone, uniffi::Record)]
pub struct Header {
    pub name: String,
    pub value: String,
}

fn pairs(headers: Vec<Header>) -> Vec<(String, String)> {
    headers.into_iter().map(|header| (header.name, header.value)).collect()
}

#[derive(uniffi::Record)]
pub struct AddRequest {
    pub url: String,
    /// The folder from the settings if missing.
    #[uniffi(default)]
    pub directory: Option<String>,
    /// A suggestion. The engine makes it safe and never overwrites files.
    #[uniffi(default)]
    pub filename: Option<String>,
    #[uniffi(default)]
    pub headers: Vec<Header>,
    #[uniffi(default)]
    pub cookies: Option<String>,
    #[uniffi(default)]
    pub referrer: Option<String>,
    #[uniffi(default)]
    pub user_agent: Option<String>,
    #[uniffi(default)]
    pub connections: Option<u32>,
    /// Bytes per second; `0` means unlimited.
    #[uniffi(default)]
    pub speed_limit: u64,
    #[uniffi(default)]
    pub start_paused: bool,
}

impl From<AddRequest> for engine::AddRequest {
    fn from(request: AddRequest) -> Self {
        Self {
            directory: request.directory.map(Into::into),
            filename: request.filename,
            headers: pairs(request.headers),
            cookies: request.cookies,
            referrer: request.referrer,
            user_agent: request.user_agent,
            connections: request.connections,
            speed_limit: request.speed_limit,
            start_paused: request.start_paused,
            ..Self::new(request.url)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Settings {
    pub download_dir: String,
    /// Per download, from 1 to 32.
    pub connections: u32,
    /// Simultaneous downloads, from 1 to 20.
    pub max_concurrent: u32,
    /// Bytes per second for everything together; `0` means unlimited.
    pub speed_limit: u64,
    /// Attempts without progress before a download fails, up to 100.
    pub max_retries: u32,
}

impl From<engine::Settings> for Settings {
    fn from(settings: engine::Settings) -> Self {
        Self {
            download_dir: settings.download_dir.to_string_lossy().into_owned(),
            connections: settings.connections,
            max_concurrent: settings.max_concurrent,
            speed_limit: settings.speed_limit,
            max_retries: settings.max_retries,
        }
    }
}

/// What is missing stays as it is.
#[derive(uniffi::Record)]
pub struct SettingsChange {
    #[uniffi(default)]
    pub download_dir: Option<String>,
    #[uniffi(default)]
    pub connections: Option<u32>,
    #[uniffi(default)]
    pub max_concurrent: Option<u32>,
    #[uniffi(default)]
    pub speed_limit: Option<u64>,
    #[uniffi(default)]
    pub max_retries: Option<u32>,
}

impl From<SettingsChange> for engine::SettingsPatch {
    fn from(change: SettingsChange) -> Self {
        Self {
            download_dir: change.download_dir.map(Into::into),
            connections: change.connections,
            max_concurrent: change.max_concurrent,
            speed_limit: change.speed_limit,
            max_retries: change.max_retries,
        }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum EngineEvent {
    /// Replaces everything received before.
    Snapshot {
        downloads: Vec<Download>,
        settings: Settings,
    },
    Added {
        download: Download,
    },
    /// State changes at once, plain progress at most four times a second.
    Updated {
        download: Download,
    },
    Removed {
        id: u64,
    },
    SettingsChanged {
        settings: Settings,
    },
}

impl From<engine::Snapshot> for EngineEvent {
    fn from(snapshot: engine::Snapshot) -> Self {
        Self::Snapshot {
            downloads: snapshot.downloads.into_iter().map(Into::into).collect(),
            settings: snapshot.settings.into(),
        }
    }
}

impl From<engine::EngineEvent> for EngineEvent {
    fn from(event: engine::EngineEvent) -> Self {
        match event {
            engine::EngineEvent::Added(info) => Self::Added { download: info.into() },
            engine::EngineEvent::Updated(info) => Self::Updated { download: info.into() },
            engine::EngineEvent::Removed(id) => Self::Removed { id },
            engine::EngineEvent::Settings(settings) => Self::SettingsChanged { settings: settings.into() },
        }
    }
}

/// `reason` is fit for the user.
#[derive(Debug, uniffi::Error)]
pub enum EngineError {
    NotFound {
        reason: String,
    },
    /// Unacceptable input, such as an unsupported link.
    Invalid {
        reason: String,
    },
    /// The server's answer is not what was asked for.
    Rejected {
        reason: String,
    },
    /// Not possible in the download's current state.
    WrongState {
        reason: String,
    },
    Io {
        reason: String,
    },
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self::NotFound { reason }
        | Self::Invalid { reason }
        | Self::Rejected { reason }
        | Self::WrongState { reason }
        | Self::Io { reason }) = self;
        f.write_str(reason)
    }
}

impl std::error::Error for EngineError {}

impl From<core::Error> for EngineError {
    fn from(error: core::Error) -> Self {
        let reason = error.to_string();
        match error {
            core::Error::NotFound(_) => Self::NotFound { reason },
            core::Error::Invalid(_) => Self::Invalid { reason },
            core::Error::Rejected(_) => Self::Rejected { reason },
            core::Error::WrongState(_) => Self::WrongState { reason },
            core::Error::Io(_) => Self::Io { reason },
        }
    }
}

/// A running download for the system to continue.
#[derive(uniffi::Record)]
pub struct HandOver {
    pub id: u64,
    pub url: String,
    /// For the request of every piece, next to its `range`.
    pub headers: Vec<Header>,
    pub pieces: Vec<Piece>,
}

/// The bytes from `start` up to, but not including, `end`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Piece {
    pub start: u64,
    pub end: u64,
    /// The value of the `Range` header.
    pub range: String,
}

impl From<core::HandOver> for HandOver {
    fn from(order: core::HandOver) -> Self {
        let headers = order.headers.into_iter().map(|(name, value)| Header { name, value });
        let pieces = order.pieces.into_iter().map(|piece| Piece {
            start: piece.start,
            end: piece.end,
            range: piece.range(),
        });
        Self { id: order.id, url: order.url, headers: headers.collect(), pieces: pieces.collect() }
    }
}

/// The complete answer to the request for one piece.
#[derive(uniffi::Record)]
pub struct FetchedPiece {
    pub status: u16,
    /// All response headers.
    pub headers: Vec<Header>,
    /// Path of a file with the body. The engine copies it and leaves it in place.
    pub file: String,
}

impl From<FetchedPiece> for core::FetchedPiece {
    fn from(piece: FetchedPiece) -> Self {
        Self { status: piece.status, headers: pairs(piece.headers), file: piece.file.into() }
    }
}
