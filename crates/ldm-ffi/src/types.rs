use std::collections::HashMap;

use ldm_engine::types::{
    self as engine, Category, Kind, MediaRequest, MediaSettings, Priority, ProxySettings, TimeWindow,
    ToolOrigin,
};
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
    /// The programs for videos that the app brings along. Without them, there are no videos from web pages.
    #[uniffi(default)]
    pub media: Option<MediaPrograms>,
}

/// How to start yt-dlp and what it needs. All paths are absolute. See `docs/videos.md`.
#[derive(uniffi::Record)]
pub struct MediaPrograms {
    /// The program and its first arguments, such as Python and `{yt-dlp}`, which stands for the newest copy
    /// of `yt_dlp_file`.
    pub yt_dlp: Vec<String>,
    /// The file `yt-dlp` of a release, which holds its code as an archive for Python.
    #[uniffi(default)]
    pub yt_dlp_file: Option<String>,
    /// A folder for newer copies of that file, and for nothing else. Without it there are no updates.
    #[uniffi(default)]
    pub update_dir: Option<String>,
    /// For yt-dlp and everything it starts, such as `PYTHONHOME` and `LD_LIBRARY_PATH`.
    #[uniffi(default)]
    pub environment: HashMap<String, String>,
    #[uniffi(default)]
    pub ffmpeg: Option<String>,
    /// The kind and the path, as in `quickjs:/path/to/qjs`. Also possible are `deno`, `node` and `bun`.
    #[uniffi(default)]
    pub js_runtime: Option<String>,
}

#[cfg(all(feature = "videos", not(target_os = "ios")))]
impl From<MediaPrograms> for ldm_media::Bundled {
    fn from(programs: MediaPrograms) -> Self {
        Self {
            command: programs.yt_dlp.into_iter().map(Into::into).collect(),
            environment: programs.environment.into_iter().map(|(name, value)| (name, value.into())).collect(),
            yt_dlp: programs.yt_dlp_file.map(Into::into),
            updates: programs.update_dir.map(Into::into),
            ffmpeg: programs.ffmpeg.map(Into::into),
            js_runtime: programs.js_runtime,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DownloadState {
    Queued,
    Connecting,
    Downloading,
    Retrying,
    Checking,
    /// Everything has arrived; picture and sound are being joined, or an archive unpacked.
    Processing,
    Paused,
    /// A complete torrent that is still sent to others.
    Seeding,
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
            engine::DownloadState::Checking => Self::Checking,
            engine::DownloadState::Processing => Self::Processing,
            engine::DownloadState::Paused => Self::Paused,
            engine::DownloadState::Seeding => Self::Seeding,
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
    /// The complete file is at `path`.
    pub has_file: bool,
    pub kind: Kind,
    pub priority: Priority,
    /// Servers, mirrors or peers that are sending right now.
    pub sources: u32,
    /// By a torrent, over its whole life.
    pub uploaded: u64,
    pub upload_speed: u64,
    /// The file was compared with a published checksum, or with that of a torrent.
    pub verified: bool,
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
    /// `Category::id`
    pub category: Option<String>,
    /// Queued, but not before this time (Unix seconds).
    pub start_at: Option<u64>,
    /// The page on which the link was, for getting a new one.
    pub page: Option<String>,
    /// Failed because the address does not work any more. `renew` helps.
    pub needs_new_link: bool,
    /// The finished file is a web page, although the address did not look like one.
    pub is_page: bool,
    /// Folder with the content of the finished archive.
    pub unpacked: Option<String>,
    /// Ready to show: "Paused", "Failed: the server answered 404 Not Found".
    pub status_text: String,
    /// "12.4 MB of 80.1 MB"
    pub size_text: String,
    /// "3.2 MB/s", empty when not transferring
    pub speed_text: String,
    /// "2 min 10 s left", empty when unknown
    pub eta_text: String,
    /// "120 kB/s", empty when nothing is sent
    pub upload_text: String,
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
            has_file: info.state.has_file(),
            kind: info.kind,
            priority: info.priority,
            sources: info.sources,
            uploaded: info.uploaded,
            upload_speed: info.upload_speed,
            verified: info.verified,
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
            category: info.category,
            start_at: info.start_at,
            page: info.page,
            needs_new_link: info.needs_new_link,
            is_page: info.is_page,
            unpacked: info.unpacked.map(|folder| folder.to_string_lossy().into_owned()),
            status_text: info.text.status,
            size_text: info.text.size,
            speed_text: info.text.speed,
            eta_text: info.text.eta,
            upload_text: info.text.upload,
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

#[derive(Default, uniffi::Record)]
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
    /// Normal if missing.
    #[uniffi(default)]
    pub priority: Option<Priority>,
    /// `sha256:` and the hash in hexadecimal; also `sha1:`, `sha512:` and `md5:`.
    #[uniffi(default)]
    pub checksum: Option<String>,
    /// Other addresses of the same file. They get neither cookies nor extra headers.
    #[uniffi(default)]
    pub mirrors: Vec<String>,
    /// Content of a `.torrent` file in Base64. Then `url` may be empty.
    #[uniffi(default)]
    pub torrent: Option<String>,
    /// Which files of a torrent to fetch, by index. All if missing.
    #[uniffi(default)]
    pub files: Option<Vec<u32>>,
    /// Look for a video or sound on the page at `url`.
    #[uniffi(default)]
    pub media: Option<MediaRequest>,
    /// Name of a folder below the download folder, for what belongs together.
    #[uniffi(default)]
    pub folder: Option<String>,
    /// `Category::id`, if not by the name of the file.
    #[uniffi(default)]
    pub category: Option<String>,
    /// Not before this time (Unix seconds).
    #[uniffi(default)]
    pub start_at: Option<u64>,
    /// Overrides `Settings::unpack`.
    #[uniffi(default)]
    pub unpack: Option<bool>,
    /// Fails with `Known` if it is in the list already.
    #[uniffi(default)]
    pub refuse_known: bool,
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
            priority: request.priority.unwrap_or_default(),
            checksum: request.checksum,
            mirrors: request.mirrors,
            torrent: request.torrent,
            files: request.files,
            media: request.media,
            folder: request.folder,
            category: request.category,
            start_at: request.start_at,
            unpack: request.unpack,
            if_known: if request.refuse_known { engine::IfKnown::Refuse } else { engine::IfKnown::Add },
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
    /// Fetch parts of a file from its mirrors as well: those the server announces and, for release
    /// files of GitHub, `github_proxies`. Only for files with a published checksum.
    pub use_mirrors: bool,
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
    pub media: MediaSettings,
}

impl From<engine::Settings> for Settings {
    fn from(settings: engine::Settings) -> Self {
        Self {
            download_dir: settings.download_dir.to_string_lossy().into_owned(),
            connections: settings.connections,
            max_concurrent: settings.max_concurrent,
            speed_limit: settings.speed_limit,
            max_retries: settings.max_retries,
            use_mirrors: settings.use_mirrors,
            github_proxies: settings.github_proxies,
            upload_limit: settings.upload_limit,
            seed_ratio: settings.seed_ratio,
            torrent_port: settings.torrent_port,
            torrent_upnp: settings.torrent_upnp,
            extra_trackers: settings.extra_trackers,
            tracker_lists: settings.tracker_lists,
            proxy: settings.proxy,
            categories: settings.categories,
            sort_into_folders: settings.sort_into_folders,
            unpack: settings.unpack,
            delete_unpacked: settings.delete_unpacked,
            download_hours: settings.download_hours,
            slow_hours: settings.slow_hours,
            slow_now: settings.slow_now,
            slow_limit: settings.slow_limit,
            media: settings.media,
        }
    }
}

/// What is missing stays as it is.
#[derive(Default, uniffi::Record)]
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
    #[uniffi(default)]
    pub use_mirrors: Option<bool>,
    #[uniffi(default)]
    pub github_proxies: Option<Vec<String>>,
    #[uniffi(default)]
    pub upload_limit: Option<u64>,
    #[uniffi(default)]
    pub seed_ratio: Option<u32>,
    #[uniffi(default)]
    pub torrent_port: Option<u16>,
    #[uniffi(default)]
    pub torrent_upnp: Option<bool>,
    #[uniffi(default)]
    pub extra_trackers: Option<bool>,
    #[uniffi(default)]
    pub tracker_lists: Option<Vec<String>>,
    #[uniffi(default)]
    pub proxy: Option<ProxySettings>,
    #[uniffi(default)]
    pub categories: Option<Vec<Category>>,
    #[uniffi(default)]
    pub sort_into_folders: Option<bool>,
    #[uniffi(default)]
    pub unpack: Option<bool>,
    #[uniffi(default)]
    pub delete_unpacked: Option<bool>,
    #[uniffi(default)]
    pub download_hours: Option<TimeWindow>,
    #[uniffi(default)]
    pub slow_hours: Option<TimeWindow>,
    #[uniffi(default)]
    pub slow_now: Option<bool>,
    #[uniffi(default)]
    pub slow_limit: Option<u64>,
    #[uniffi(default)]
    pub media: Option<MediaSettings>,
}

impl From<SettingsChange> for engine::SettingsPatch {
    fn from(change: SettingsChange) -> Self {
        Self {
            download_dir: change.download_dir.map(Into::into),
            connections: change.connections,
            max_concurrent: change.max_concurrent,
            speed_limit: change.speed_limit,
            max_retries: change.max_retries,
            use_mirrors: change.use_mirrors,
            github_proxies: change.github_proxies,
            upload_limit: change.upload_limit,
            seed_ratio: change.seed_ratio,
            torrent_port: change.torrent_port,
            torrent_upnp: change.torrent_upnp,
            extra_trackers: change.extra_trackers,
            tracker_lists: change.tracker_lists,
            proxy: change.proxy,
            categories: change.categories,
            sort_into_folders: change.sort_into_folders,
            unpack: change.unpack,
            delete_unpacked: change.delete_unpacked,
            download_hours: change.download_hours,
            slow_hours: change.slow_hours,
            slow_now: change.slow_now,
            slow_limit: change.slow_limit,
            media: change.media,
            ..Self::default()
        }
    }
}

/// What holds for all downloads right now.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EngineStatus {
    /// Unix seconds until which downloads wait because of `Settings::download_hours`.
    pub waits_until: Option<u64>,
    /// `Settings::slow_limit` is in force, by the clock or by hand.
    pub is_slow: bool,
}

impl From<engine::EngineStatus> for EngineStatus {
    fn from(status: engine::EngineStatus) -> Self {
        Self { waits_until: status.waits_until, is_slow: status.is_slow }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum EngineEvent {
    /// Replaces everything received before.
    Snapshot {
        downloads: Vec<Download>,
        settings: Settings,
        status: EngineStatus,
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
    StatusChanged {
        status: EngineStatus,
    },
}

impl From<engine::Snapshot> for EngineEvent {
    fn from(snapshot: engine::Snapshot) -> Self {
        Self::Snapshot {
            downloads: snapshot.downloads.into_iter().map(Into::into).collect(),
            settings: snapshot.settings.into(),
            status: snapshot.status.into(),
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
            engine::EngineEvent::Status(status) => Self::StatusChanged { status: status.into() },
        }
    }
}

/// The programs that fetch videos.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MediaTools {
    /// False without `Config::media`, as on the iPhone. Then nothing about videos works.
    pub is_supported: bool,
    /// All that is required is there.
    pub is_ready: bool,
    pub tools: Vec<MediaTool>,
    /// What `install_media_tools` would fetch, in bytes; `0` if everything is recent.
    pub download_size: u64,
    /// From 0 to 1 while that is running.
    pub progress: Option<f64>,
    /// Why the last attempt failed. Fit for the user.
    pub error: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct MediaTool {
    /// Such as "yt-dlp".
    pub name: String,
    /// What it is for, in a few words.
    pub purpose: String,
    pub is_required: bool,
    pub origin: ToolOrigin,
    pub version: Option<String>,
    /// Such as "Old. Some sites may not work with it".
    pub note: Option<String>,
}

impl From<engine::MediaTools> for MediaTools {
    fn from(tools: engine::MediaTools) -> Self {
        let tool = |tool: engine::MediaTool| MediaTool {
            name: tool.name,
            purpose: tool.purpose,
            is_required: tool.is_required,
            origin: tool.origin,
            version: tool.version,
            note: tool.note,
        };
        Self {
            is_supported: tools.is_supported,
            is_ready: tools.is_ready,
            tools: tools.tools.into_iter().map(tool).collect(),
            download_size: tools.download_size,
            progress: tools.progress,
            error: tools.error,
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
    /// It is in the list already, as `id`.
    Known {
        id: u64,
        reason: String,
    },
    /// Nothing on the page that could be fetched as a video.
    NoMedia {
        reason: String,
    },
    /// The site shows this only to users who are logged in.
    NeedsLogin {
        reason: String,
    },
    /// Videos do not work here.
    NoTools {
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
        | Self::Known { reason, .. }
        | Self::NoMedia { reason }
        | Self::NeedsLogin { reason }
        | Self::NoTools { reason }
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
            core::Error::Known(id) => Self::Known { id, reason },
            core::Error::NoMedia(_) => Self::NoMedia { reason },
            core::Error::NeedsLogin(_) => Self::NeedsLogin { reason },
            core::Error::NeedsTools => Self::NoTools { reason },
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
