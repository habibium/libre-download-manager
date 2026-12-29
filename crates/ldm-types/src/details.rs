//! What a view of a single download or of all traffic shows. Clients ask for it while they show it,
//! about once a second, so it stays out of the events.

use serde::{Deserialize, Serialize};

use crate::{DownloadId, MediaDetails};

/// Length of [`DownloadDetails::map`].
pub const MAP_CELLS: usize = 256;
/// The most samples in a history, one per second.
pub const HISTORY_SECONDS: usize = 300;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadDetails {
    pub id: DownloadId,
    /// How complete each stretch of the file is, in percent. All stretches have the same length.
    /// Empty while the length is unknown.
    pub map: Vec<u8>,
    /// Bytes per second, one sample per second, the latest last. Goes back to the start of the engine
    /// at most.
    pub speed_history: Vec<u64>,
    /// The same for what a torrent sends.
    pub upload_history: Vec<u64>,
    pub connections: Vec<Connection>,
    pub sources: Vec<Source>,
    /// Over the time that the download was running.
    pub average_speed: u64,
    pub peak_speed: u64,
    pub active_seconds: u64,
    /// What the finished file is compared with, such as `sha256:9f86d0…`.
    pub checksum: Option<String>,
    pub torrent: Option<TorrentDetails>,
    pub media: Option<MediaDetails>,
}

/// A connection that is receiving a part of the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Connection {
    /// Index into [`DownloadDetails::sources`].
    pub source: u32,
    /// The part it works on, and how far it is.
    pub start: u64,
    pub position: u64,
    pub end: u64,
    pub speed: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceRole {
    /// The address that the user or the browser gave.
    #[default]
    Origin,
    /// Announced by the server or given by the user.
    Mirror,
    /// One of `Settings::github_proxies`.
    Proxy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    /// Known, but not needed so far.
    #[default]
    Idle,
    Active,
    /// Much slower than the others, so it is used no more.
    Slow,
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    /// Without anything secret, such as `objects.githubusercontent.com`.
    pub host: String,
    pub role: SourceRole,
    pub state: SourceState,
    pub connections: u32,
    pub speed: u64,
    pub downloaded: u64,
    /// Why it is slow or has failed. Fit for the user.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TorrentDetails {
    /// Hexadecimal.
    pub info_hash: String,
    /// Empty until the peers have sent the list.
    pub files: Vec<TorrentFile>,
    /// Those with a connection, the fastest first, at most 100.
    pub peers: Vec<Peer>,
    pub known_peers: u32,
    pub trackers: Vec<String>,
    pub piece_length: u32,
    pub pieces: u32,
    /// Only its trackers may tell about peers.
    pub is_private: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TorrentFile {
    /// Counts from 0. Show it to people counting from 1, if at all.
    pub index: u32,
    /// Below the folder of the torrent, with `/` between the parts.
    pub path: String,
    pub size: u64,
    pub downloaded: u64,
    pub selected: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Peer {
    pub address: String,
    /// Such as "qBittorrent 5.1".
    pub client: String,
    pub speed: u64,
    pub upload_speed: u64,
    /// From 0 to 1.
    pub progress: f64,
}

/// What a torrent holds, before it is added.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TorrentPreview {
    pub name: String,
    pub info_hash: String,
    pub total: u64,
    pub files: Vec<TorrentFile>,
}

/// All downloads together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub speed: u64,
    pub upload_speed: u64,
    /// As in [`DownloadDetails::speed_history`], always up to now.
    pub speed_history: Vec<u64>,
    pub upload_history: Vec<u64>,
    /// The last 31 days, oldest first, without hours in which nothing happened. By the hour, so that
    /// a client can make days of its own time zone from them.
    pub hours: Vec<Traffic>,
    /// Since the first start.
    pub total_downloaded: u64,
    pub total_uploaded: u64,
    pub total_files: u64,
    /// On the drive of the download folder.
    pub free_space: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Traffic {
    /// Unix seconds of the start of the hour.
    pub hour: u64,
    pub downloaded: u64,
    pub uploaded: u64,
    /// Finished downloads.
    pub files: u32,
}
