//! Embeddable download engine.
//!
//! Knows nothing about processes, sockets or IPC, so that phones can link it as
//! a library. All network access goes through [`Transport`].

mod checksum;
mod disk;
mod engine;
mod error;
mod filename;
mod history;
mod http;
mod limiter;
mod media;
mod mirrors;
#[cfg(target_os = "macos")]
mod quarantine;
mod segments;
mod sharing;
mod source;
mod sources;
mod statistics;
mod store;
mod torrent;
mod transfer;
mod transport;
mod worker;

pub use engine::{Engine, EngineConfig, FetchedPiece, HandOver, Piece, Timing, TorrentPatience};
pub use error::Error;
pub use http::{HttpTransport, is_public};
pub use ldm_types as types;
pub use media::{
    MediaClient, MediaContext, MediaError, MediaErrorKind, MediaFacts, MediaFound, MediaHost, MediaJob,
    MediaOutcome, MediaPhase, MediaProgress,
};
pub use torrent::{
    MagnetFacts, Resolved, RunningTorrent, TorrentClient, TorrentFacts, TorrentHost, TorrentInsight,
    TorrentJob, TorrentNetwork, TorrentNumbers, TorrentOutcome, TorrentPhase, TorrentPlace, TorrentSettings,
    TorrentTraffic,
};
pub use transport::{Body, BoxFuture, Redirect, Request, Response, Route, Transport, TransportError};

/// Lets clients treat files as the engine does.
pub mod files {
    pub use crate::disk::{
        Identity, complete, identity, identity_at, open_or_create, part_name, read_at, rename_new, sync,
        sync_data, sync_parent, write_at,
    };
    pub use crate::filename::{numbered, sanitize};
    pub use crate::store::write_private;
    pub use crate::worker::disk_error;
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
