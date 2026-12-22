//! Runs the engine against a misbehaving server, through the public API only.

mod changed;
mod events;
mod handover;
mod headers;
mod impostors;
mod limits;
mod names;
mod queue;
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
