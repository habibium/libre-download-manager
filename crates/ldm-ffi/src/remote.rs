//! Types without paths and tuples, which Kotlin and Swift can use as they are. The macro needs a copy of
//! each definition, and the compiler checks it against the original.

use ldm_engine::types::{
    Category, Connection, Cookie, DownloadDetails, Kind, Link, LinkKind, Login, MediaDetails, MediaEntry,
    MediaFormat, MediaPreview, MediaQuality, MediaRequest, MediaSettings, PageLinks, Peer, Priority,
    ProxyMode, ProxySettings, QueueMove, Source, SourceRole, SourceState, Stats, Subtitle, TimeWindow,
    ToolOrigin, TorrentDetails, TorrentFile, TorrentPreview, Traffic,
};

#[uniffi::remote(Enum)]
pub enum Kind {
    /// A file from a web or FTP server.
    Http,
    Torrent,
    /// A video or sound from a web page.
    Media,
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
    pub media: Option<MediaDetails>,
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

#[uniffi::remote(Enum)]
pub enum MediaFormat {
    /// The best picture and sound, in the kind of file that holds them.
    Best,
    /// MP4 with H.264 and AAC, as far as the site has them. Plays on televisions and old devices.
    Compatible,
    /// Only the sound, as the site has it.
    Audio,
    /// Only the sound, converted to MP3.
    Mp3,
}

#[uniffi::remote(Enum)]
pub enum ProxyMode {
    /// What the system or the environment says.
    System,
    None,
    /// `ProxySettings::url`
    Manual,
}

#[uniffi::remote(Enum)]
pub enum QueueMove {
    First,
    Earlier,
    Later,
    Last,
}

#[uniffi::remote(Enum)]
pub enum LinkKind {
    File,
    /// A magnet link or a `.torrent` file.
    Torrent,
    /// A page of a site with videos, for `MediaRequest`.
    Media,
    /// Probably a web page and not a file.
    Page,
}

/// As the browser has it. `Debug` hides the value; keep it that way.
#[uniffi::remote(Record)]
pub struct Cookie {
    /// With a dot in front if it also counts for the names below.
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    pub secure: bool,
    /// Unix seconds; missing if it ends with the browser.
    pub expires: Option<u64>,
}

/// Makes a page a video instead of a file.
#[uniffi::remote(Record)]
pub struct MediaRequest {
    pub format: MediaFormat,
    /// Lines of the picture, such as 1080: the best that has no more. Without it, the best of all.
    pub max_height: Option<u32>,
    /// Languages, such as `en`. Those that the site has are put into the file.
    pub subtitles: Vec<String>,
    /// Used only if the site refuses without them. Never sent to other sites.
    pub cookies: Vec<Cookie>,
}

#[uniffi::remote(Record)]
pub struct MediaQuality {
    /// Of the shorter side, so that a tall video of a phone has 1080 as well. `0` if the site does not tell,
    /// and then it is the only one.
    pub height: u32,
    /// Pictures per second.
    pub fps: u32,
    pub is_hdr: bool,
    /// Picture and sound together, often only estimated.
    pub size: Option<u64>,
}

#[uniffi::remote(Record)]
pub struct Subtitle {
    /// For `MediaRequest::subtitles`.
    pub language: String,
    pub name: String,
    /// Written by a program.
    pub is_automatic: bool,
}

#[uniffi::remote(Record)]
pub struct MediaEntry {
    pub url: String,
    pub title: String,
    pub duration: Option<u64>,
}

/// What a page offers, before anything is fetched.
#[uniffi::remote(Record)]
pub struct MediaPreview {
    /// To add it with. Not always the address that was asked about.
    pub url: String,
    pub title: String,
    /// Who made it, or the channel. May be empty.
    pub author: String,
    /// Such as "YouTube".
    pub site: String,
    /// Seconds.
    pub duration: Option<u64>,
    /// Still running, so nobody knows how long it gets.
    pub is_live: bool,
    /// JPEG, PNG or WebP in Base64, at most 512 KB.
    pub thumbnail: Option<String>,
    /// The best first, one for each height. Empty if there is only sound.
    pub qualities: Vec<MediaQuality>,
    /// Of the sound alone, as far as it is known.
    pub audio_size: Option<u64>,
    pub subtitles: Vec<Subtitle>,
    /// Of a playlist or channel, at most 1000. Then the fields above describe the list, and each entry
    /// becomes a download of its own.
    pub entries: Vec<MediaEntry>,
}

/// In `DownloadDetails`. Empty until yt-dlp has read the page.
#[uniffi::remote(Record)]
pub struct MediaDetails {
    pub title: String,
    pub author: String,
    pub site: String,
    pub duration: Option<u64>,
    /// What was chosen, such as "1080p60 · VP9 · Opus".
    pub quality: String,
}

#[uniffi::remote(Enum)]
pub enum ToolOrigin {
    Missing,
    /// Installed by the user or the system.
    System,
    /// Fetched by the engine into its own folder.
    Own,
    /// Part of the app.
    Bundled,
}

/// How videos are fetched if a request does not say it, and how the tools are kept.
#[uniffi::remote(Record)]
pub struct MediaSettings {
    pub format: MediaFormat,
    pub max_height: Option<u32>,
    pub subtitles: Vec<String>,
    /// Keep the programs that the engine has fetched itself up to date.
    pub update_tools: bool,
}

/// Hours of the week in local time.
#[uniffi::remote(Record)]
pub struct TimeWindow {
    pub is_on: bool,
    /// Bit 0 is Monday, bit 6 Sunday. A window over midnight belongs to the day on which it begins.
    pub days: u8,
    /// Minutes since midnight, below 1440. The same twice means the whole day.
    pub from: u16,
    pub to: u16,
}

/// Files of one kind.
#[uniffi::remote(Record)]
pub struct Category {
    /// Stays the same when the name changes. Clients have symbols for those of `Category::defaults`.
    pub id: String,
    pub name: String,
    /// Below the download folder, or anywhere if absolute. Used with `Settings::sort_into_folders`.
    pub folder: String,
    /// In lower case and without a dot. The first category that has one of a file gets it.
    pub extensions: Vec<String>,
}

/// `Debug` hides the address, because it may hold a password.
#[uniffi::remote(Record)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    /// `http://`, `https://`, `socks5://` or `socks5h://`, with a name and password if it wants them.
    pub url: String,
    /// Reached directly: names, with those below them, or addresses. `<local>` stands for the network
    /// around this device.
    pub bypass: Vec<String>,
}

/// A name and password for a site. The password stays in the engine.
#[uniffi::remote(Record)]
pub struct Login {
    /// Such as `files.example.org`, with a port if it is not the usual one.
    pub host: String,
    pub username: String,
}

/// Found in a text or on a page. Judged by its address alone; nobody was asked.
#[uniffi::remote(Record)]
pub struct Link {
    pub url: String,
    pub kind: LinkKind,
    /// As far as the address tells.
    pub filename: Option<String>,
    /// `Category::id`
    pub category: Option<String>,
    /// What the page shows for it. May be empty.
    pub label: String,
}

/// Everything that a web page leads to.
#[uniffi::remote(Record)]
pub struct PageLinks {
    pub title: String,
    /// In the order of the page, each once, at most 10,000.
    pub links: Vec<Link>,
}
