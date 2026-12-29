//! Runs the engine against a misbehaving server, through the public API only.

#[cfg(not(target_vendor = "apple"))]
mod addresses;
mod categories;
mod changed;
mod checksums;
mod connections;
mod crashes;
mod events;
mod ftp;
mod github;
mod handover;
mod headers;
mod hold;
mod hours;
mod impostors;
mod insight;
mod limits;
mod logins;
mod mirrors;
mod names;
mod network;
mod pages;
mod plans;
mod priority;
mod proxy;
#[cfg(target_os = "macos")]
mod quarantine;
mod queue;
mod redirects;
mod relocate;
mod remove;
mod renew;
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
