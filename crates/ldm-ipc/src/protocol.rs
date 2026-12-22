//! Methods and message envelopes.

use ldm_types::{
    AddRequest, DownloadDetails, DownloadId, DownloadInfo, Priority, Settings, SettingsPatch, Stats,
    TorrentPreview,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Raised whenever a change would break an older client.
pub const PROTOCOL_VERSION: u32 = 2;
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
    PauseAll = "download.pause_all"(Empty) -> Empty;
    /// Resumes paused downloads only; failed and cancelled ones stay as they are.
    ResumeAll = "download.resume_all"(Empty) -> Empty;
    /// Drops completed, failed and cancelled entries. Finished files stay on disk.
    ClearFinished = "download.clear_finished"(Empty) -> Empty;

    /// Lists the files of a torrent without adding it. Takes a while for magnet links, whose list
    /// comes from other users.
    InspectTorrent = "torrent.inspect"(InspectParams) -> TorrentPreview;

    GetStats = "stats.get"(Empty) -> Stats;

    GetSettings = "settings.get"(Empty) -> Settings;
    UpdateSettings = "settings.update"(SettingsPatch) -> Settings;

    /// Turns the connection into an event stream; see `Client::subscribe`.
    Subscribe = "events.subscribe"(Empty) -> Empty;
}
