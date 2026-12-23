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
mod mirrors;
#[cfg(target_os = "macos")]
mod quarantine;
mod segments;
mod sharing;
mod source;
mod sources;
mod statistics;
mod store;
mod transfer;
mod transport;
mod worker;

pub use engine::{Engine, EngineConfig, FetchedPiece, HandOver, Piece, Timing};
pub use error::Error;
pub use http::HttpTransport;
pub use ldm_types as types;
pub use transport::{Body, BoxFuture, Redirect, Request, Response, Route, Transport, TransportError};

pub type Result<T, E = Error> = std::result::Result<T, E>;
