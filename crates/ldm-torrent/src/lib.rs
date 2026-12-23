//! BitTorrent for the download engine, made for it: one HTTP and TLS stack, limits that change while
//! a torrent runs, and bounds for everything that strangers may fill.

mod address;
mod bencode;
mod bitfield;
mod dht;
mod discovery;
mod lsd;
mod metainfo;
mod network;
mod picker;
mod random;
mod storage;
mod tracker;
mod upnp;
mod wire;

use std::sync::Arc;

const CLIENT: &str = concat!("Libre Download Manager ", env!("CARGO_PKG_VERSION"));
const USER_AGENT: &str = concat!("LibreDownloadManager/", env!("CARGO_PKG_VERSION"));

/// Ways to find other users. Private torrents use none of them.
#[derive(Debug, Clone)]
pub struct Options {
    /// Nodes of the DHT to begin with, as `host:port`. Without any, it is not used.
    pub bootstrap: Arc<[String]>,
    /// Calls for others in the same network.
    pub local_discovery: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            bootstrap: dht::BOOTSTRAP.iter().map(ToString::to_string).collect(),
            // iOS would ask for access to the local network, for very little.
            local_discovery: !cfg!(target_os = "ios"),
        }
    }
}
