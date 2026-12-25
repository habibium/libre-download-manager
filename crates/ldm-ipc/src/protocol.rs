//! Methods and message envelopes.

use std::fmt;
use std::path::PathBuf;

use ldm_types::{
    AddRequest, Cookie, DownloadDetails, DownloadId, DownloadInfo, EngineStatus, Link, Login, MediaPreview,
    MediaTools, PageLinks, Priority, QueueMove, Settings, SettingsPatch, Stats, TorrentPreview, WhenDone,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Raised whenever a change would break an older client.
pub const PROTOCOL_VERSION: u32 = 3;
/// Leaves room for large `.torrent` files in Base64.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Notification methods sent after `events.subscribe`.
pub const NOTIFY_SNAPSHOT: &str = "snapshot";
pub const NOTIFY_EVENT: &str = "event";
pub const NOTIFY_SHUTDOWN: &str = "shutdown";

pub mod error_code {
    pub const PARSE: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL: i64 = -32603;
    /// No download has the given id.
    pub const NOT_FOUND: i64 = 1;
    /// The request is well-formed but unacceptable, such as an unsupported URL.
    pub const INVALID: i64 = 2;
    /// `verify` was set and the server did not hand out the expected file.
    pub const REJECTED: i64 = 3;
    /// Not possible in the download's current state.
    pub const WRONG_STATE: i64 = 4;
    /// `AddRequest::if_known` refused it. `RpcError::data` names the download that is there.
    pub const KNOWN: i64 = 5;
    /// Videos need programs that are missing. `media.install_tools` fetches them.
    pub const NEEDS_TOOLS: i64 = 6;
    /// The page has no video that can be fetched.
    pub const NO_MEDIA: i64 = 7;
    /// The site shows this only to users who are logged in.
    pub const NEEDS_LOGIN: i64 = 8;
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    /// One sentence that can be shown to the user.
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<ErrorData>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ErrorData {
    pub id: DownloadId,
}

pub trait Method {
    const NAME: &'static str;
    type Params: Serialize + DeserializeOwned;
    type Output: Serialize + DeserializeOwned;
}

macro_rules! methods {
    ($($(#[$doc:meta])* $type:ident = $name:literal ($params:ty) -> $output:ty;)*) => {
        $(
            $(#[$doc])*
            pub enum $type {}
            impl Method for $type {
                const NAME: &'static str = $name;
                type Params = $params;
                type Output = $output;
            }
        )*
    };
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Empty {}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Id {
    pub id: DownloadId,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Remove {
    pub id: DownloadId,
    /// Also delete the finished file. Partial data is always deleted.
    #[serde(default)]
    pub delete_file: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SpeedLimit {
    pub id: DownloadId,
    /// Bytes per second; `0` means unlimited.
    pub speed_limit: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct SetPriorityParams {
    pub id: DownloadId,
    pub priority: Priority,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelectFilesParams {
    pub id: DownloadId,
    /// Indexes from `TorrentFile`.
    pub files: Vec<u32>,
}

/// One of the two.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InspectParams {
    /// A magnet link or the address of a `.torrent` file.
    pub url: Option<String>,
    /// Content of a `.torrent` file in Base64.
    pub torrent: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MoveParams {
    pub id: DownloadId,
    pub to: QueueMove,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct StartAtParams {
    pub id: DownloadId,
    /// Unix seconds, or `None` for as soon as possible.
    pub start_at: Option<u64>,
}

/// What is missing stays as it is.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RelocateParams {
    pub id: DownloadId,
    pub filename: Option<String>,
    pub directory: Option<PathBuf>,
}

/// A new address for the same file. `Debug` hides cookies and header values; keep it that way.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RenewParams {
    pub id: DownloadId,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub cookies: Option<String>,
    pub referrer: Option<String>,
    pub user_agent: Option<String>,
}

impl fmt::Debug for RenewParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenewParams").field("id", &self.id).field("url", &self.url).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct AwaitLinkParams {
    pub id: DownloadId,
    /// False to stop waiting.
    pub awaits: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Text {
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PageParams {
    pub url: String,
    /// Used only if the site refuses without them.
    pub cookies: Vec<Cookie>,
}

/// `Debug` hides the password; keep it that way.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LoginParams {
    pub host: String,
    pub username: String,
    pub password: String,
}

impl fmt::Debug for LoginParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginParams").field("host", &self.host).finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Host {
    pub host: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WhenDoneParams {
    pub action: WhenDone,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineInfo {
    pub version: String,
    pub protocol: u32,
    pub pid: u32,
}

methods! {
    Info = "engine.info"(Empty) -> EngineInfo;
    /// Saves progress and exits. Unfinished downloads continue on the next start.
    Shutdown = "engine.shutdown"(Empty) -> Empty;
    /// What the computer does once, when all downloads are done. `nothing` takes it back, also during the
    /// last minute before it happens.
    SetWhenDone = "engine.when_done"(WhenDoneParams) -> EngineStatus;

    Add = "download.add"(AddRequest) -> DownloadInfo;
    List = "download.list"(Empty) -> Vec<DownloadInfo>;
    Get = "download.get"(Id) -> DownloadInfo;
    Pause = "download.pause"(Id) -> DownloadInfo;
    /// Also retries failed and restarts cancelled downloads.
    Resume = "download.resume"(Id) -> DownloadInfo;
    Cancel = "download.cancel"(Id) -> DownloadInfo;
    RemoveDownload = "download.remove"(Remove) -> Empty;
    SetSpeedLimit = "download.set_speed_limit"(SpeedLimit) -> DownloadInfo;
    SetPriority = "download.set_priority"(SetPriorityParams) -> DownloadInfo;
    /// For a view of one download, asked for about once a second.
    Details = "download.details"(Id) -> DownloadDetails;
    /// Changes which files of a torrent are fetched.
    SelectFiles = "download.select_files"(SelectFilesParams) -> DownloadInfo;
    /// Changes the place among the queued downloads of the same priority.
    MoveInQueue = "download.move"(MoveParams) -> DownloadInfo;
    /// Plans the start of a download that is not running, or brings it forward.
    SetStartAt = "download.start_at"(StartAtParams) -> DownloadInfo;
    /// Renames or moves the file, finished or not. Never overwrites anything.
    Relocate = "download.relocate"(RelocateParams) -> DownloadInfo;
    /// Goes on from a new address, if it leads to the same file.
    Renew = "download.renew"(RenewParams) -> DownloadInfo;
    /// Lets the next matching download from the browser renew this one, for ten minutes.
    AwaitLink = "download.await_link"(AwaitLinkParams) -> DownloadInfo;
    /// Unpacks a finished archive into a folder next to it.
    Unpack = "download.unpack"(Id) -> DownloadInfo;
    PauseAll = "download.pause_all"(Empty) -> Empty;
    /// Resumes paused downloads only; failed and cancelled ones stay as they are.
    ResumeAll = "download.resume_all"(Empty) -> Empty;
    /// Drops completed, failed and cancelled entries. Finished files stay on disk.
    ClearFinished = "download.clear_finished"(Empty) -> Empty;

    /// Lists the files of a torrent without adding it. Takes a while for magnet links, whose list
    /// comes from other users.
    InspectTorrent = "torrent.inspect"(InspectParams) -> TorrentPreview;

    /// Finds the links in a text, and makes many of one with a pattern: `[001-120]`, `[a-f]`, `{jpg,png}`.
    /// Asks nobody.
    ReadLinks = "links.read"(Text) -> Vec<Link>;
    /// Everything that a web page leads to.
    InspectPage = "page.links"(PageParams) -> PageLinks;

    /// What yt-dlp finds on a page. Takes several seconds.
    InspectMedia = "media.inspect"(PageParams) -> MediaPreview;
    GetMediaTools = "media.tools"(Empty) -> MediaTools;
    /// Fetches what is missing or old. Answers at once; `media.tools` tells how far it is.
    InstallMediaTools = "media.install_tools"(Empty) -> MediaTools;
    /// Deletes what the engine has fetched itself.
    RemoveMediaTools = "media.remove_tools"(Empty) -> MediaTools;

    /// Names and passwords for sites that ask for them. The passwords never come back.
    ListLogins = "logins.list"(Empty) -> Vec<Login>;
    SetLogin = "logins.set"(LoginParams) -> Vec<Login>;
    RemoveLogin = "logins.remove"(Host) -> Vec<Login>;

    GetStats = "stats.get"(Empty) -> Stats;

    GetSettings = "settings.get"(Empty) -> Settings;
    UpdateSettings = "settings.update"(SettingsPatch) -> Settings;

    /// Turns the connection into an event stream; see `Client::subscribe`.
    Subscribe = "events.subscribe"(Empty) -> Empty;
}
