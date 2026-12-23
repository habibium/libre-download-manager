//! Types without paths and tuples, which Kotlin and Swift can use as they are. The macro needs a copy of
//! each definition, and the compiler checks it against the original.

use ldm_engine::types::{
    Connection, DownloadDetails, Kind, Peer, Priority, Source, SourceRole, SourceState, Stats,
    TorrentDetails, TorrentFile, TorrentPreview, Traffic,
};

#[uniffi::remote(Enum)]
pub enum Kind {
    Http,
    Torrent,
}

/// Higher ones leave the queue first, may take the place of a lower one that can be resumed, and
/// get the larger part of a limited speed.
#[uniffi::remote(Enum)]
pub enum Priority {
    Low,
    Normal,
    High,
}

#[uniffi::remote(Enum)]
pub enum SourceRole {
    /// The address that the user or the browser gave.
    Origin,
    /// Announced by the server or given by the user.
    Mirror,
    /// One of `Settings::github_proxies`.
    Proxy,
}

#[uniffi::remote(Enum)]
pub enum SourceState {
    /// Known, but not needed so far.
    Idle,
    Active,
    /// Much slower than the others, so it is used no more.
    Slow,
    Failed,
}

/// A connection that is receiving a part of the file.
#[uniffi::remote(Record)]
pub struct Connection {
    /// Index into `DownloadDetails::sources`.
    pub source: u32,
    /// The part it works on, and how far it is.
    pub start: u64,
    pub position: u64,
    pub end: u64,
    pub speed: u64,
}

#[uniffi::remote(Record)]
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

#[uniffi::remote(Record)]
pub struct TorrentFile {
    /// Counts from 0. Show it to people counting from 1, if at all.
    pub index: u32,
    /// Below the folder of the torrent, with `/` between the parts.
    pub path: String,
    pub size: u64,
    pub downloaded: u64,
    pub selected: bool,
}

#[uniffi::remote(Record)]
pub struct Peer {
    pub address: String,
    /// Such as "qBittorrent 5.1".
    pub client: String,
    pub speed: u64,
    pub upload_speed: u64,
    /// From 0 to 1.
    pub progress: f64,
}

#[uniffi::remote(Record)]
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

#[uniffi::remote(Record)]
pub struct DownloadDetails {
    pub id: u64,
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
}

/// What a torrent holds, before it is added.
#[uniffi::remote(Record)]
pub struct TorrentPreview {
    pub name: String,
    pub info_hash: String,
    pub total: u64,
    pub files: Vec<TorrentFile>,
}

#[uniffi::remote(Record)]
pub struct Traffic {
    /// Unix seconds of the start of the hour.
    pub hour: u64,
    pub downloaded: u64,
    pub uploaded: u64,
    /// Finished downloads.
    pub files: u32,
}

/// All downloads together.
#[uniffi::remote(Record)]
pub struct Stats {
    pub speed: u64,
    pub upload_speed: u64,
    /// As in `DownloadDetails::speed_history`, always up to now.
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
