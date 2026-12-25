//! Runs the engine against a misbehaving server, through the public API only.

#[cfg(not(target_vendor = "apple"))]
mod addresses;
mod categories;
mod changed;
mod checksums;
mod connections;
mod events;
mod github;
mod handover;
mod headers;
mod hold;
mod hours;
mod impostors;
mod insight;
mod limits;
mod mirrors;
mod names;
mod network;
mod plans;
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
mod torrents;
mod transport;
mod unpack;
mod verify;
#[cfg(windows)]
mod windows;
