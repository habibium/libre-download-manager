//! The replaceable BitTorrent layer, as [`Transport`] is for HTTP.
//!
//! The engine keeps the list, the queue, names, limits and state. A client only moves the data of one
//! torrent at a time between other users and the disk. Its error texts are shown to the user.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ldm_types::{Peer, TorrentFile};
use tokio::sync::watch;

use crate::limiter::Limiter;
use crate::sources::Sources;
use crate::transport::{BoxFuture, Transport};
use crate::worker::Shared;

pub trait TorrentClient: fmt::Debug + Send + Sync + 'static {
    /// Reads the content of a `.torrent` file.
    fn read(&self, content: &[u8]) -> Result<TorrentFacts, String>;

    fn read_magnet(&self, link: &str) -> Result<MagnetFacts, String>;

    /// Asks other users for the content that a magnet link stands for, until somebody sends it.
    /// Dropping the future ends that. Needs a Tokio runtime.
    fn resolve(&self, link: &str, network: TorrentNetwork) -> BoxFuture<'static, Resolved>;

    /// Fetches what is missing and sends what is there, until told to stop. Nothing happens before
    /// the future is polled; it needs a Tokio runtime and has to be polled to the end.
    fn start(&self, job: TorrentJob) -> (Arc<dyn RunningTorrent>, BoxFuture<'static, TorrentOutcome>);

    /// What is known about a torrent that does not run. Does not look at its files.
    fn describe(&self, place: &TorrentPlace) -> TorrentInsight;

    /// Deletes partial data, and finished files as well with `finished`. Leaves everything alone that
    /// does not belong to the torrent, and folders that are not empty then. Blocks.
    fn delete(&self, place: &TorrentPlace, finished: bool) -> io::Result<()>;
}

pub trait RunningTorrent: Send + Sync + 'static {
    /// Asked for with every event, so it has to be quick.
    fn numbers(&self) -> TorrentNumbers;

    fn insight(&self) -> TorrentInsight;

    /// Fetches these files, by index, and no others.
    fn select(&self, files: Vec<u32>);

    /// Asks no more than so many users for data at the same time.
    fn limit_sources(&self, count: u32);
}

/// The engine's side of a running torrent.
pub trait TorrentHost: Send + Sync + 'static {
    fn enter(&self, phase: TorrentPhase);

    /// Keeps `resume` for the next [`TorrentPlace`]. Returns once it is safely on disk. Blocks.
    fn save(&self, resume: Vec<u8>) -> io::Result<()>;

    /// The single file of the torrent is about to get another name, because its own was taken by
    /// somebody else in the meantime. Safely on disk as well. Blocks.
    fn rename(&self, name: &str) -> io::Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TorrentPhase {
    /// Compares what is on disk with the checksums.
    Checking,
    /// Nobody is connected yet.
    Connecting,
    Downloading,
    /// All selected files are complete, checked, and at their final place.
    Complete,
}

pub enum TorrentOutcome {
    Stopped,
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TorrentFacts {
    /// Hexadecimal, lower case.
    pub info_hash: String,
    /// As its creator wrote it, so it must not be trusted.
    pub name: String,
    /// A single file rather than a folder.
    pub is_file: bool,
    pub files: Vec<TorrentFile>,
    pub trackers: Vec<String>,
    pub piece_length: u32,
    pub pieces: u32,
    pub is_private: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MagnetFacts {
    pub info_hash: String,
    pub name: Option<String>,
    pub trackers: Vec<String>,
    pub files: Option<Vec<u32>>,
}

/// What a magnet link stands for.
#[derive(Clone)]
pub struct Resolved {
    /// As if it came from a `.torrent` file.
    pub content: Arc<[u8]>,
    /// Other users that were found on the way.
    pub peers: Vec<std::net::SocketAddr>,
}

#[derive(Clone)]
pub struct TorrentPlace {
    pub content: Arc<[u8]>,
    pub directory: PathBuf,
    /// Of the file or folder in `directory`. The engine has reserved it, so whatever has this name,
    /// or that of the partial file, belongs to the torrent.
    pub name: String,
    /// By index. All if missing.
    pub selected: Option<Vec<u32>>,
    pub resume: Option<Vec<u8>>,
}

pub struct TorrentJob {
    pub place: TorrentPlace,
    pub peers: Vec<std::net::SocketAddr>,
    /// Was complete before: only send it, and fail if it is not there any more.
    pub only_seed: bool,
    /// Sent before this run.
    pub uploaded: u64,
    pub host: Arc<dyn TorrentHost>,
    pub traffic: Arc<TorrentTraffic>,
    pub network: TorrentNetwork,
    pub stop: watch::Receiver<bool>,
}

#[derive(Clone)]
pub struct TorrentNetwork {
    pub transport: Arc<dyn Transport>,
    pub settings: watch::Receiver<TorrentSettings>,
    /// To be asked about public torrents, next to those that they name themselves. They come from
    /// strangers.
    pub trackers: watch::Receiver<Arc<[String]>>,
    /// Private folder for whatever makes the next start faster.
    pub cache: PathBuf,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TorrentSettings {
    pub port: u16,
    pub upnp: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TorrentNumbers {
    /// Of the selected files.
    pub downloaded: u64,
    pub total: u64,
    /// Users with a connection, and how many of them are sending.
    pub peers: u32,
    pub sources: u32,
    /// Why nobody is found, if a tracker has told.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TorrentInsight {
    /// How complete each stretch is, in percent.
    pub map: Vec<u8>,
    /// Bytes per file, in the order of [`TorrentFacts::files`].
    pub downloaded: Vec<u64>,
    pub peers: Vec<Peer>,
    pub known_peers: u32,
}

/// Counts the data of a running torrent and holds it to the limits.
pub struct TorrentTraffic {
    pub(crate) shared: Arc<Shared>,
    pub(crate) download_limiter: Arc<Limiter>,
    pub(crate) upload_limiter: Arc<Limiter>,
    pub(crate) sent: AtomicU64,
    pub(crate) upload_speed: AtomicU64,
}

impl TorrentTraffic {
    pub fn unlimited() -> Self {
        let limiter = || Arc::new(Limiter::new(0));
        Self::new(Arc::new(Shared::new(&[], &[], Sources::none(), 0)), limiter(), limiter())
    }

    pub(crate) fn new(
        shared: Arc<Shared>,
        download_limiter: Arc<Limiter>,
        upload_limiter: Arc<Limiter>,
    ) -> Self {
        let (sent, upload_speed) = (AtomicU64::new(0), AtomicU64::new(0));
        Self { shared, download_limiter, upload_limiter, sent, upload_speed }
    }

    /// Call after receiving data; the pause that follows slows the sender down.
    pub async fn receive(&self, bytes: usize) {
        self.shared.received.fetch_add(bytes as u64, Ordering::Relaxed);
        self.shared.limiter.take(bytes).await;
        if self.shared.share.rate() > 0 {
            // All shares add up to the limit. In the queue for the common one, many small blocks
            // would lose against the large ones of other downloads.
            self.shared.share.take(bytes).await;
        } else {
            self.download_limiter.take(bytes).await;
        }
    }

    /// Call before sending data.
    pub async fn send(&self, bytes: usize) {
        self.upload_limiter.take(bytes).await;
        self.sent.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub fn received(&self) -> u64 {
        self.shared.received.load(Ordering::Relaxed)
    }

    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }
}
