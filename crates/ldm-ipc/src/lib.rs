//! The local API between the background engine process and its clients.
//!
//! JSON-RPC 2.0, one message per line. See `docs/protocol.md`.

pub mod client;
pub mod paths;
pub mod protocol;
pub mod transport;

pub use client::{Client, Error, Notification, Subscription};
pub use ldm_types as types;
pub use paths::Paths;
