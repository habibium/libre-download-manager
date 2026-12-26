//! Gets the content behind a magnet link from users who have it (BEP 9).

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ldm_engine::Resolved;
use sha1::{Digest, Sha1};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinSet;
use tokio::time::{Instant, interval, timeout_at};

use crate::CLIENT;
use crate::discovery::{Account, Discovery, Found, Request};
use crate::metainfo::{BLOCK, Hash, InfoHash, Magnet, Metainfo, wrap};
use crate::network::Network;
use crate::peer::call;
use crate::wire::{Handshake, Introduction, MAX_METADATA, METADATA, Message, Metadata};

const MAX_PARALLEL: usize = 40;
const MAX_KNOWN: usize = 1000;
/// Somebody without the content may have it a little later.
const RETRY: Duration = Duration::from_secs(45);
/// Until they send something that helps.
const PATIENCE: Duration = Duration::from_secs(20);
/// Every part gives them more time as a whole.
const TIME_PER_PART: Duration = Duration::from_secs(1);
/// For what several users send at once.
const MAX_MEMORY: usize = 2 * MAX_METADATA;

struct Known {
    last_call: Option<Instant>,
    is_busy: bool,
    /// By a tracker.
    is_named: bool,
}

pub async fn resolve(network: Arc<Network>, magnet: Magnet) -> Resolved {
    let (by_trackers, mut named) = mpsc::channel(64);
    let (by_others, mut others) = mpsc::channel(64);
    let account = Arc::new(Account::default());
    // Unknown, but not nothing: otherwise trackers would take us for somebody who has it.
    account.left.store(1, Ordering::Relaxed);
    let request = Request {
        hash: magnet.info_hash,
        trackers: magnet.trackers.iter().map(|tracker| vec![tracker.clone()]).collect(),
        is_private: false,
        account,
        is_complete: false,
        is_quiet: true,
    };
    let _discovery = Discovery::start(network.clone(), request, Found { by_trackers, by_others });
    let memory = Memory::new(MAX_MEMORY / BLOCK as usize);
    let mut known = HashMap::new();
    learn(&mut known, magnet.peers, false);
    let mut calls = JoinSet::new();
    let mut ticks = interval(Duration::from_secs(5));
    loop {
        let now = Instant::now();
        let free = known
            .iter_mut()
            .filter(|(_, known)| !known.is_busy && known.last_call.is_none_or(|last| now - last > RETRY));
        for (&address, known) in free.take(MAX_PARALLEL - calls.len()) {
            (known.last_call, known.is_busy) = (Some(now), true);
            let (peer_id, hash, share) = (network.peer_id, magnet.info_hash, memory.share());
            calls.spawn(async move { (address, fetch(address, peer_id, hash, share).await) });
        }
        tokio::select! {
            Some(more) = named.recv() => learn(&mut known, more, true),
            Some(more) = others.recv() => learn(&mut known, more, false),
            // Every end counts, not only the good ones: a failure makes room for the next call.
            Some(ended) = calls.join_next(), if !calls.is_empty() => {
                let Ok((address, result)) = ended else { continue };
                if let Some(known) = known.get_mut(&address) {
                    known.is_busy = false;
                }
                let Ok(info) = result else { continue };
                let is_private = Metainfo::from_info(&info, Vec::new(), Vec::new())
                    .is_ok_and(|meta| meta.is_private);
                known.retain(|_, known| known.is_named || !is_private);
                let first = known.remove_entry(&address).map(|(address, _)| address);
                let peers = first.into_iter().chain(known.into_keys()).collect();
                return Resolved { content: wrap(&info, &magnet.trackers).into(), peers };
            }
            _ = ticks.tick() => {}
        }
    }
}

fn learn(known: &mut HashMap<SocketAddr, Known>, peers: Vec<SocketAddr>, is_named: bool) {
    for peer in peers {
        if let Some(known) = known.get_mut(&peer) {
            known.is_named |= is_named;
            continue;
        }
        if known.len() >= MAX_KNOWN {
            // Whoever names thousands that do not exist must not keep out the others.
            let mut failed = known.iter().filter(|(_, known)| known.last_call.is_some() && !known.is_busy);
            let Some(failed) = failed.next().map(|(peer, _)| *peer) else { return };
            known.remove(&failed);
        }
        known.insert(peer, Known { last_call: None, is_busy: false, is_named });
    }
}

/// What all users together may send at the same time. When it runs out, whoever holds the most gives
/// way, so that a few large claims do not keep others from sending what is wanted.
pub struct Memory {
    most: usize,
    shares: Mutex<HashMap<u64, usize>>,
    next: AtomicU64,
    changed: Notify,
}

pub struct Share {
    memory: Arc<Memory>,
    id: u64,
}

impl Memory {
    /// In parts of the metadata.
    pub fn new(most: usize) -> Arc<Self> {
        let (shares, next, changed) = (Mutex::default(), AtomicU64::new(0), Notify::new());
        Arc::new(Self { most, shares, next, changed })
    }

    pub fn share(self: &Arc<Self>) -> Share {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.shares.lock().unwrap().insert(id, 0);
        Share { memory: self.clone(), id }
    }
}

impl Share {
    /// Room for one more part. `false` if this one has to give way.
    fn take(&self) -> bool {
        let mut shares = self.memory.shares.lock().unwrap();
        let Some(own) = shares.get_mut(&self.id) else { return false };
        *own += 1;
        if shares.values().sum::<usize>() > self.memory.most {
            let largest = shares.iter().max_by_key(|(_, parts)| **parts).map(|(id, _)| *id);
            largest.and_then(|id| shares.remove(&id));
            self.memory.changed.notify_waiters();
        }
        shares.contains_key(&self.id)
    }

    /// Returns once somebody else needs the room.
    async fn is_lost(&self) {
        loop {
            let changed = self.memory.changed.notified();
            if !self.memory.shares.lock().unwrap().contains_key(&self.id) {
                return;
            }
            changed.await;
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.memory.shares.lock().unwrap().remove(&self.id);
    }
}

async fn fetch(address: SocketAddr, peer_id: Hash, hash: InfoHash, share: Share) -> io::Result<Vec<u8>> {
    let useless = || io::Error::from(io::ErrorKind::NotFound);
    let own = Handshake { info_hash: hash, peer_id, has_extensions: true, is_fast: false, has_dht: false };
    let (mut stream, other) = call(address, own).await?;
    if !other.has_extensions {
        return Err(useless());
    }
    tokio::select! {
        info = receive(&mut stream, hash, &share) => info,
        () = share.is_lost() => Err(useless()),
    }
}

/// After the greetings.
pub async fn receive(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    hash: InfoHash,
    share: &Share,
) -> io::Result<Vec<u8>> {
    let useless = || io::Error::from(io::ErrorKind::NotFound);
    let introduction = Introduction { client: CLIENT.into(), metadata: METADATA, ..Introduction::default() };
    let mut bytes = Vec::new();
    Message::Extended(0, introduction.encode()).encode(&mut bytes);
    // Neither signs of life nor a trickle may hold a place for long.
    let start = Instant::now();
    let mut deadline = start + PATIENCE;
    timeout_at(deadline, stream.write_all(&bytes)).await??;

    let mut parts: Vec<Option<Vec<u8>>> = Vec::new();
    let (mut size, mut missing) = (0, 0);
    loop {
        let message = timeout_at(deadline, Message::read(stream)).await??;
        match message {
            Message::Extended(0, payload) if parts.is_empty() => {
                let introduction = Introduction::decode(&payload).ok_or_else(useless)?;
                size =
                    introduction.metadata_size.filter(|_| introduction.metadata != 0).ok_or_else(useless)?;
                missing = size.div_ceil(BLOCK as usize);
                parts = vec![None; missing];
                let mut requests = Vec::new();
                for piece in 0..missing as u32 {
                    let request = Metadata::Request(piece).encode(0);
                    Message::Extended(introduction.metadata, request).encode(&mut requests);
                }
                timeout_at(deadline, stream.write_all(&requests)).await??;
            }
            Message::Extended(METADATA, payload) => match Metadata::decode(&payload).ok_or_else(useless)? {
                Metadata::Data { piece, data } => {
                    let length = size.saturating_sub(piece as usize * BLOCK as usize).min(BLOCK as usize);
                    let part =
                        parts.get_mut(piece as usize).filter(|part| part.is_none()).ok_or_else(useless)?;
                    if data.len() != length || !share.take() {
                        return Err(useless());
                    }
                    *part = Some(data.to_vec());
                    missing -= 1;
                    let there = (parts.len() - missing) as u32;
                    deadline = (Instant::now() + PATIENCE).min(start + PATIENCE + TIME_PER_PART * there);
                }
                Metadata::Reject => return Err(useless()),
                Metadata::Request(_) => {}
            },
            // Data was not asked for.
            Message::Piece { .. } => return Err(useless()),
            _ => {}
        }
        if missing == 0 && !parts.is_empty() {
            let info: Vec<u8> = parts.into_iter().flatten().flatten().collect();
            let is_right = Hash::from(Sha1::digest(&info)) == hash.0;
            let is_usable = is_right && Metainfo::from_info(&info, Vec::new(), Vec::new()).is_ok();
            return is_usable.then_some(info).ok_or_else(useless);
        }
    }
}

#[cfg(test)]
mod tests {
    use ldm_engine::{HttpTransport, TorrentNetwork, TorrentSettings};
    use ldm_testserver::Content;
    use ldm_testserver::torrent::{TestTorrent, Tracker};
    use tokio::io::{AsyncReadExt, DuplexStream, duplex};
    use tokio::net::{TcpListener, UdpSocket};
    use tokio::sync::watch;
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::Options;
    use crate::dht::Dht;

    /// Sends metadata of this size, the first `count` parts at once, and then only signs of life.
    async fn send(mut stream: impl AsyncRead + AsyncWrite + Unpin, info: Vec<u8>, count: usize) {
        let introduction =
            Introduction { metadata: METADATA, metadata_size: Some(info.len()), ..Introduction::default() };
        let mut bytes = Vec::new();
        Message::Extended(0, introduction.encode()).encode(&mut bytes);
        for (piece, data) in info.chunks(BLOCK as usize).enumerate().take(count) {
            let part = Metadata::Data { piece: piece as u32, data }.encode(info.len());
            Message::Extended(METADATA, part).encode(&mut bytes);
        }
        // Whatever is asked for, it is on its way already.
        while stream.write_all(&bytes).await.is_ok() {
            bytes = vec![0; 4];
            sleep(Duration::from_secs(5)).await;
        }
    }

    fn pipe() -> (DuplexStream, DuplexStream) {
        duplex(64 * 1024 * 1024)
    }

    #[tokio::test(start_paused = true)]
    async fn signs_of_life_are_not_enough() {
        let (mut own, other) = pipe();
        let sender = tokio::spawn(send(other, vec![0; 10 * BLOCK as usize], 9));
        let start = Instant::now();
        let share = Memory::new(100).share();
        let exchange = receive(&mut own, InfoHash([0; 20]), &share);
        assert!(timeout(PATIENCE * 5, exchange).await.expect("an end").is_err());
        assert!(start.elapsed() <= PATIENCE + Duration::from_secs(1), "{:?}", start.elapsed());
        sender.abort();
    }

    #[test]
    fn whoever_holds_the_most_gives_way() {
        let memory = Memory::new(10);
        let [small, large, other] = [(); 3].map(|()| memory.share());
        assert!((0..6).all(|_| large.take()) && (0..4).all(|_| other.take()));
        assert!(small.take() && !large.take() && other.take());
        drop(other);
        assert!((0..9).all(|_| small.take()) && !small.take());
        assert_eq!(memory.shares.lock().unwrap().len(), 0);
    }

    fn network(folder: &std::path::Path, bootstrap: Vec<String>) -> Arc<Network> {
        let options = Options { bootstrap: bootstrap.into(), local_discovery: false };
        let settings = watch::channel(TorrentSettings::default()).1;
        let trackers = watch::channel(Arc::default()).1;
        let (transport, cache) = (Arc::new(HttpTransport::new()), folder.to_owned());
        Network::start(Arc::new(options), TorrentNetwork { transport, settings, trackers, cache })
    }

    /// Has the metadata, or says that it has that much more of it.
    async fn owner(torrent: &TestTorrent, claim: Option<usize>) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let info = claim.map_or(torrent.info(), |size| vec![0; size]);
        let count = info.len().div_ceil(BLOCK as usize) - usize::from(claim.is_some());
        let own = Handshake {
            info_hash: InfoHash(torrent.info_hash()),
            peer_id: crate::random::bytes(),
            has_extensions: true,
            is_fast: false,
            has_dht: false,
        };
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let info = info.clone();
                tokio::spawn(async move {
                    let mut greeting = [0; crate::wire::HANDSHAKE];
                    stream.read_exact(&mut greeting).await?;
                    // The liars come first.
                    sleep(Duration::from_millis(if claim.is_some() { 0 } else { 700 })).await;
                    stream.write_all(&own.encode()).await?;
                    send(stream, info, count).await;
                    Ok::<_, io::Error>(())
                });
            }
        });
        address
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_few_large_claims_do_not_keep_out_the_others() {
        let torrent = TestTorrent::file("a.bin", Content::new(1, 200_000)).piece_length(16);
        assert!(torrent.info().len() > 10 * BLOCK as usize);
        let mut owners = vec![owner(&torrent, None).await];
        for _ in 0..3 {
            owners.push(owner(&torrent, Some(MAX_METADATA)).await);
        }
        let tracker = Tracker::start().await;
        let link = Magnet::parse(&tracker.magnet(&torrent, &owners)).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let search = resolve(network(folder.path(), Vec::new()), link);
        let found = timeout(Duration::from_secs(15), search).await.expect("the honest one");
        assert_eq!(found.peers[0], owners[0]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn private_torrents_only_keep_users_of_their_trackers() {
        let public = TestTorrent::file("a.bin", Content::new(1, 200_000));
        let node = async |bootstrap: Vec<String>| {
            Dht::start(UdpSocket::bind("127.0.0.1:0").await.unwrap(), bootstrap.into(), Vec::new())
        };
        let first = node(Vec::new()).await;
        let bootstrap = vec![format!("127.0.0.1:{}", first.port)];
        let mut nodes = Vec::new();
        for _ in 0..10 {
            nodes.push(node(bootstrap.clone()).await);
        }
        for torrent in [public.clone().private(), public] {
            let hash = InfoHash(torrent.info_hash());
            let stranger = owner(&torrent, None).await;
            let (found, mut announced) = mpsc::channel(64);
            let mut rounds = 0;
            while !matches!(timeout(Duration::from_millis(500), announced.recv()).await, Ok(Some(_))) {
                nodes[2].find(hash, Some(stranger.port()), found.clone()).await;
                nodes[7].find(hash, None, found.clone()).await;
                rounds += 1;
                assert!(rounds < 30, "the nodes do not know each other");
            }
            // Is known to the tracker, but does not answer.
            let member: SocketAddr = ([127, 0, 0, 1], 1).into();
            let tracker = Tracker::start().await;
            let link = Magnet::parse(&tracker.magnet(&torrent, &[member])).unwrap();
            let folder = tempfile::tempdir().unwrap();
            let network = network(folder.path(), bootstrap.clone());
            let search = resolve(network.clone(), link);
            let resolved = timeout(Duration::from_secs(20), search).await.expect("the stranger has it");
            let is_private = Metainfo::parse(&resolved.content).unwrap().is_private;
            assert_eq!(resolved.peers.contains(&stranger), !is_private);
            assert!(resolved.peers.contains(&member));
            // Nobody else may hear of us before that is clear.
            nodes[7].find(hash, None, found).await;
            while let Ok(Some(peers)) = timeout(Duration::from_secs(1), announced.recv()).await {
                assert!(peers.iter().all(|peer| *peer == stranger), "{peers:?}");
            }
        }
    }
}
