//! Offers two torrents on this computer, to try the apps without the public. Ends with Ctrl+C.
//!
//! Everything comes at full speed, so limit the speed in the app to have something to look at.
//! An argument replaces the port 8802; 0 picks a free one.

#[path = "../tests/swarm/support.rs"]
#[allow(dead_code)]
mod support;

use std::net::SocketAddr;

use ldm_testserver::torrent::{TestTorrent, Tracker};
use ldm_testserver::{Body, Content, Resource, TestServer};
use support::{MB, User};

#[tokio::main(worker_threads = 2)]
async fn main() {
    let port = std::env::args().nth(1).map_or(8802, |port| port.parse().expect("a port"));
    let address: SocketAddr = ([127, 0, 0, 1], port).into();
    let server = TestServer::bind(address).expect("the port is free");
    let tracker = Tracker::start().await;
    let folder = [
        ("Talks/01 Opening.mkv", Content::new(1, 60 * MB)),
        ("Talks/02 How files travel.mkv", Content::new(2, 90 * MB)),
        ("Slides/opening.pdf", Content::new(3, 2 * MB)),
        ("Slides/how files travel.pdf", Content::new(4, 3 * MB)),
        ("readme.txt", Content::new(5, 2000)),
    ];
    let torrents = [
        ("folder", TestTorrent::folder("Conference 2026", &folder)),
        ("file", TestTorrent::file("disk-image.iso", Content::new(6, 80 * MB))),
    ];
    let mut seeds = Vec::new();
    for (path, torrent) in torrents {
        let torrent = torrent.piece_length(256 * 1024).tracker(tracker.http());
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        tracker.add_peer(&torrent, seed.address());
        let path = format!("/{path}.torrent");
        let mut file = Resource::html("").content_type("application/x-bittorrent");
        file.body = Body::Bytes(torrent.content().into());
        println!(
            "{}\n{}\n{}\n",
            torrent.name,
            server.mount(&path, file).url(),
            torrent.magnet(&[seed.address()])
        );
        seeds.push(seed);
    }
    let ports: Vec<String> = seeds.iter().map(|seed| seed.address().port().to_string()).collect();
    println!("For an Android device, forward the ports of the server, the tracker and the seeds:");
    let tracker = tracker.http().split([':', '/']).nth(4).unwrap_or_default().to_owned();
    let site = server.url("/").split([':', '/']).nth(4).unwrap_or_default().to_owned();
    println!("for port in {site} {tracker} {}; do adb reverse tcp:$port tcp:$port; done", ports.join(" "));
    std::future::pending::<()>().await;
}
