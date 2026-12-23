//! A user with librqbit: `interop TORRENT-OR-MAGNET FOLDER PORT [PEER…]`. Runs until standard input closes.

use std::io::Read;
use std::time::Duration;

use librqbit::{AddTorrent, AddTorrentOptions, ListenerMode, ListenerOptions, Session, SessionOptions};

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [source, folder, port, peers @ ..] = &arguments[..] else { panic!("too few arguments") };
    let port: u16 = port.parse().unwrap();
    let options = SessionOptions {
        dht: None,
        disable_local_service_discovery: true,
        listen: Some(ListenerOptions {
            mode: ListenerMode::TcpOnly,
            listen_addr: ([127, 0, 0, 1], port).into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let session = Session::new_with_opts(folder.into(), options).await.unwrap();
    let torrent = match source.starts_with("magnet:") {
        true => AddTorrent::from_url(source.clone()),
        false => AddTorrent::from_bytes(std::fs::read(source).unwrap()),
    };
    let options = AddTorrentOptions {
        overwrite: true,
        initial_peers: Some(peers.iter().map(|peer| peer.parse().unwrap()).collect()),
        ..Default::default()
    };
    let torrent = session.add_torrent(torrent, Some(options)).await.unwrap().into_handle().unwrap();
    std::thread::spawn(|| {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        std::process::exit(0);
    });
    loop {
        let stats = torrent.stats();
        println!(
            r#"{{"phase":"{}","downloaded":{},"sent":{}}}"#,
            if stats.finished { "Complete" } else { "Downloading" },
            stats.progress_bytes,
            stats.uploaded_bytes
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
