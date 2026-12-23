//! Runs the engine against a misbehaving server, through the public API only.

mod changed;
mod checksums;
mod connections;
mod events;
mod handover;
mod headers;
mod hold;
mod impostors;
mod insight;
mod limits;
mod names;
mod priority;
#[cfg(target_os = "macos")]
mod quarantine;
mod queue;
mod redirects;
mod remove;
mod resume;
mod retry;
mod segments;
mod servers;
mod state;
mod support;
mod transport;
mod verify;
#[cfg(windows)]
mod windows;
