//! BitTorrent for the download engine, made for it: one HTTP and TLS stack, limits that change while
//! a torrent runs, and bounds for everything that strangers may fill.

mod address;
mod bencode;
mod bitfield;
mod dht;
mod lsd;
mod metainfo;
mod picker;
mod random;
mod storage;
mod tracker;
mod wire;

const CLIENT: &str = concat!("Libre Download Manager ", env!("CARGO_PKG_VERSION"));
const USER_AGENT: &str = concat!("LibreDownloadManager/", env!("CARGO_PKG_VERSION"));
