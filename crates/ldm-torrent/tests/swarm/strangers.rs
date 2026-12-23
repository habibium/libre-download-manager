//! Users who do not play by the rules, or only know the oldest ones. Written by hand, byte by byte.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ldm_engine::TorrentClient;
use ldm_testserver::Content;
use ldm_testserver::torrent::{TestTorrent, Tracker};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use crate::support::*;

const BLOCK: usize = 16 * 1024;

fn handshake(torrent: &TestTorrent, flags: [u8; 8]) -> Vec<u8> {
    [b"\x13BitTorrent protocol", &flags[..], &torrent.info_hash(), b"-XX0000-", &rand_id()].concat()
}

fn rand_id() -> [u8; 12] {
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{count:012}").into_bytes().try_into().unwrap()
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn message(id: u8, payload: &[u8]) -> Vec<u8> {
    [&(payload.len() as u32 + 1).to_be_bytes()[..], &[id], payload].concat()
}

async fn read_message(stream: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
    loop {
        let length = stream.read_u32().await? as usize;
        if length > 0 {
            let mut bytes = vec![0; length];
            stream.read_exact(&mut bytes).await?;
            return Ok((bytes[0], bytes[1..].to_vec()));
        }
    }
}

/// Knows neither the extensions nor the faster protocol, and changes data on its way if asked to.
struct Stranger {
    address: SocketAddr,
    connections: Arc<AtomicU64>,
    task: JoinHandle<()>,
}

impl Drop for Stranger {
    fn drop(&mut self) {
        self.task.abort();
    }
}

type Change = Arc<dyn Fn(u32, u32, &mut Vec<u8>) + Send + Sync>;

impl Stranger {
    async fn start(torrent: &TestTorrent, change: Change) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Arc::new(AtomicU64::new(0));
        let (torrent, count) = (Arc::new(torrent.clone()), connections.clone());
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(Self::serve(stream, torrent.clone(), change.clone()));
            }
        });
        Self { address, connections, task }
    }

    async fn serve(mut stream: TcpStream, torrent: Arc<TestTorrent>, change: Change) -> std::io::Result<()> {
        let mut greeting = [0; 68];
        stream.read_exact(&mut greeting).await?;
        stream.write_all(&handshake(&torrent, [0; 8])).await?;
        let pieces = torrent.size().div_ceil(u64::from(torrent.piece_length)) as usize;
        let mut bits = vec![0u8; pieces.div_ceil(8)];
        (0..pieces).for_each(|piece| bits[piece / 8] |= 0x80 >> (piece % 8));
        stream.write_all(&message(5, &bits)).await?;
        stream.write_all(&message(1, &[])).await?;
        loop {
            let (id, payload) = read_message(&mut stream).await?;
            assert!(id < 10, "message {id} is new, and we have not said that we know it");
            if id == 6 {
                let number = |at: usize| u32::from_be_bytes(payload[at..at + 4].try_into().unwrap());
                let (piece, offset, length) = (number(0), number(4), number(8));
                let mut data = torrent.piece(piece)[offset as usize..][..length as usize].to_vec();
                change(piece, offset, &mut data);
                stream.write_all(&message(7, &[&payload[..8], &data].concat())).await?;
            }
        }
    }
}

fn honest() -> Change {
    Arc::new(|_, _, _| {})
}

fn file(size: u64) -> TestTorrent {
    TestTorrent::file("a.bin", Content::new(1, size))
}

#[test]
fn the_oldest_protocol_is_enough() {
    run(async {
        let torrent = file(3 * MB + 5);
        let stranger = Stranger::start(&torrent, honest()).await;
        let mut user = User::new(&torrent);
        user.peers = vec![stranger.address];
        user.start();
        user.complete().await;
        torrent.assert_files(user.folder.path());
    });
}

#[test]
fn a_liar_is_found_out_and_avoided() {
    run(async {
        let torrent = file(6 * MB);
        // One block in every piece is wrong, so that all who sent a part of it look guilty at first.
        let lie: Change = Arc::new(|_, offset, data| {
            if offset == BLOCK as u32 {
                data[7] ^= 0x40;
            }
        });
        let liar = Stranger::start(&torrent, lie).await;
        let mut user = User::new(&torrent);
        user.peers = vec![liar.address];
        user.start();
        user.wait("the end of the acquaintance", |user| {
            user.traffic.received() > 0 && user.running().numbers().peers == 0
        })
        .await;
        user.stop().await;
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        user.peers.push(seed.address());
        user.start();
        user.complete().await;
        torrent.assert_files(user.folder.path());
        // What was on its way when the first wrong piece came to light is lost, but no more is asked for.
        assert!(user.traffic.received() < 18 * MB, "{} bytes for 6 MB", user.traffic.received());
        assert!(liar.connections.load(Ordering::Relaxed) <= 3);
    });
}

#[test]
fn a_liar_in_a_good_company_does_not_stop_the_others() {
    run(async {
        let torrent = file(8 * MB).piece_length(256 * 1024);
        let lie: Change = Arc::new(|piece, _, data| {
            if piece % 3 == 0 {
                data[0] ^= 1;
            }
        });
        let liar = Stranger::start(&torrent, lie).await;
        let good = Stranger::start(&torrent, honest()).await;
        let other = Stranger::start(&torrent, honest()).await;
        let mut user = User::new(&torrent);
        user.peers = vec![liar.address, good.address, other.address];
        user.start();
        // All of them have the same address, but only one of them lies.
        user.complete().await;
        torrent.assert_files(user.folder.path());
    });
}

/// Connects to a user and sends something. Returns whether they hang up on us.
async fn send_to(user: &User, torrent: &TestTorrent, flags: [u8; 8], bytes: &[u8]) -> bool {
    let mut stream = TcpStream::connect(user.address()).await.unwrap();
    stream.write_all(&handshake(torrent, flags)).await.unwrap();
    let _ = stream.write_all(bytes).await;
    let mut buffer = vec![0; 4096];
    let end = async { while matches!(stream.read(&mut buffer).await, Ok(1..)) {} };
    timeout(Duration::from_secs(2), end).await.is_ok()
}

#[test]
fn nonsense_ends_the_conversation() {
    run(async {
        let torrent = file(MB);
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        let extended = [0, 0, 0, 0, 0, 0x10, 0, 0x04];
        let huge = [&u32::MAX.to_be_bytes()[..], &[5]].concat();
        let unasked = message(7, &[&[0; 8][..], &[1; BLOCK]].concat());
        let beyond =
            message(6, &[&99u32.to_be_bytes()[..], &0u32.to_be_bytes(), &1u32.to_be_bytes()].concat());
        let overflow = message(
            6,
            &[&15u32.to_be_bytes()[..], &u32::MAX.to_be_bytes(), &16384u32.to_be_bytes()].concat(),
        );
        for (what, bytes) in [
            ("a message of 4 GB", huge),
            ("data that nobody asked for", unasked),
            ("a request for a piece that does not exist", beyond),
            ("a request that overflows", overflow),
            ("a bitfield of the wrong size", message(5, &[0xff; 100])),
            ("a request that is cut off", message(6, &[0; 11])),
        ] {
            assert!(send_to(&seed, &torrent, extended, &bytes).await, "{what} is accepted");
        }
        // What may be a newer version, or a harmless mistake, does no harm.
        for (what, bytes) in [
            ("an unknown message", message(77, b"hello")),
            ("extensions that make no sense", message(20, b"\0nonsense")),
            ("a list of users that makes no sense", message(20, b"\x02d5:addedi1ee")),
            ("a metadata request beyond the end", message(20, b"\x01d8:msg_typei0e5:piecei4294967295ee")),
        ] {
            assert!(!send_to(&seed, &torrent, extended, &bytes).await, "{what} ends the conversation");
        }
        // Somebody who wants another torrent, or does not speak the protocol at all.
        assert!(send_to(&seed, &file(5), extended, &[]).await);
        let mut stream = TcpStream::connect(seed.address()).await.unwrap();
        stream.write_all(&b"GET / HTTP/1.1\r\n\r\n".repeat(10)).await.unwrap();
        assert!(!matches!(timeout(Duration::from_secs(2), stream.read(&mut [0; 10])).await, Ok(Ok(1..))));

        let user = User::new(&torrent).knows(&[&seed]).started();
        user.complete().await;
    });
}

#[test]
fn somebody_who_asks_without_end_is_shown_the_door() {
    run(async {
        let torrent = file(MB);
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        let mut stream = TcpStream::connect(seed.address()).await.unwrap();
        stream.write_all(&handshake(&torrent, [0, 0, 0, 0, 0, 0, 0, 0x04])).await.unwrap();
        stream.write_all(&message(15, &[])).await.unwrap();
        stream.write_all(&message(2, &[])).await.unwrap();
        // Wants the same block again and again, and does not read any of them.
        sleep(Duration::from_millis(300)).await;
        let request = message(6, &[0u32, 0, 16384].map(u32::to_be_bytes).concat());
        let flood = request.repeat(2000);
        let sending = async { while stream.write_all(&flood).await.is_ok() {} };
        assert!(timeout(Duration::from_secs(10), sending).await.is_ok(), "it still listens");
    });
}

#[test]
fn false_metadata_is_not_believed() {
    run(async {
        let torrent = file(MB);
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let liar = listener.local_addr().unwrap();
        let (copy, was_asked) = (torrent.clone(), Arc::new(AtomicBool::new(false)));
        let asked = was_asked.clone();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut greeting = [0; 68];
            stream.read_exact(&mut greeting).await.unwrap();
            stream.write_all(&handshake(&copy, [0, 0, 0, 0, 0, 0x10, 0, 0])).await.unwrap();
            let introduction = b"\0d1:md11:ut_metadatai3ee13:metadata_sizei100ee";
            stream.write_all(&message(20, introduction)).await.unwrap();
            while let Ok((id, payload)) = read_message(&mut stream).await {
                if id == 20 && payload[0] == 3 {
                    asked.store(true, Ordering::Relaxed);
                    let data =
                        [&b"\x01d8:msg_typei1e5:piecei0e10:total_sizei100ee"[..], &[b'x'; 100]].concat();
                    stream.write_all(&message(20, &data)).await.unwrap();
                }
            }
        });
        let user = User::new(&torrent);
        let tracker = Tracker::start().await;
        let search = user.client.resolve(&tracker.magnet(&torrent, &[liar]), user.network());
        assert!(timeout(Duration::from_secs(1), search).await.is_err());
        assert!(was_asked.load(Ordering::Relaxed));
        let link = tracker.magnet(&torrent, &[seed.address()]);
        let found = user.client.resolve(&link, user.network()).await;
        assert_eq!(user.client.read(&found.content).unwrap().info_hash, torrent.hash_text());
    });
}

#[test]
fn silent_callers_do_not_keep_out_the_others() {
    run(async {
        let torrent = file(MB);
        let user = User::new(&torrent).started();
        user.wait("the start", |user| !user.phases().is_empty()).await;
        let mut silent = Vec::new();
        for _ in 0..100 {
            silent.push(TcpStream::connect(user.address()).await.unwrap());
        }
        let mut stream = TcpStream::connect(user.address()).await.unwrap();
        stream.write_all(&handshake(&torrent, [0; 8])).await.unwrap();
        let mut greeting = [0; 68];
        let answer = timeout(Duration::from_secs(5), stream.read_exact(&mut greeting)).await;
        assert!(answer.is_ok_and(|answer| answer.is_ok()));
        drop(silent);
    });
}

#[test]
fn endless_lists_of_users_do_not_fill_the_memory() {
    run(async {
        let torrent = file(MB);
        let user = User::new(&torrent).started();
        user.wait("the start", |user| !user.phases().is_empty()).await;
        let seen = Arc::new(Mutex::new(0));
        let mut tasks = Vec::new();
        for caller in 0..30u8 {
            let (address, torrent, seen) = (user.address(), torrent.clone(), seen.clone());
            tasks.push(tokio::spawn(async move {
                let Ok(mut stream) = TcpStream::connect(address).await else { return };
                stream.write_all(&handshake(&torrent, [0, 0, 0, 0, 0, 0x10, 0, 0])).await.unwrap();
                stream.write_all(&message(20, b"\0d1:md6:ut_pexi1eee")).await.unwrap();
                let peers: Vec<u8> =
                    (0..5000u16).flat_map(|n| [10, caller, (n >> 8) as u8, n as u8, 1, 1]).collect();
                let list = [format!("\x02d5:added{}:", peers.len()).as_bytes(), &peers, b"e"].concat();
                for _ in 0..20 {
                    if stream.write_all(&message(20, &list)).await.is_err() {
                        return;
                    }
                }
                *seen.lock().unwrap() += 1;
                sleep(Duration::from_secs(3)).await;
            }));
        }
        sleep(Duration::from_secs(2)).await;
        let known = user.running().insight().known_peers;
        assert!((1..=2000).contains(&known), "{known} users");
        assert!(*seen.lock().unwrap() > 0);
        tasks.iter().for_each(JoinHandle::abort);
    });
}
