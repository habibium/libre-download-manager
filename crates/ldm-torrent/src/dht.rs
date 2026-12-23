//! The distributed hash table: other users keep the lists that a tracker would (BEP 5, BEP 32).
//!
//! One instance per kind of address, each with a table of its own.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use sha1::{Digest, Sha1};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;
use tokio::time::{Instant, MissedTickBehavior, interval};

use crate::address::{canonical, is_credible};
use crate::bencode::{self, Dictionary, Value};
use crate::metainfo::{Hash, InfoHash};
use crate::random;
use crate::wire::{compact, compact_v4, compact_v6};

pub const BOOTSTRAP: [&str; 4] = [
    "router.bittorrent.com:6881",
    "dht.libtorrent.org:25401",
    "dht.transmissionbt.com:6881",
    "router.utorrent.com:6881",
];

/// Nodes per bucket, and how many are asked in the end.
const K: usize = 8;
const PARALLEL: usize = 5;
const MAX_CANDIDATES: usize = 160;
const QUERY_TIMEOUT: Duration = Duration::from_secs(4);
const TICK: Duration = Duration::from_millis(500);
const MAX_FAILURES: u8 = 2;
/// After this silence a node is asked whether it is still there.
const STALE: Duration = Duration::from_secs(12 * 60);
const SECRET_LIFE: Duration = Duration::from_secs(5 * 60);
const PEER_LIFE: Duration = Duration::from_secs(30 * 60);
/// What others may store here.
const MAX_HASHES: usize = 256;
const MAX_PEERS: usize = 64;
/// Fits into one packet.
const MAX_VALUES: usize = 40;
/// Queries of others per tick; more go unanswered.
const MAX_QUERIES: u32 = 60;
const MAX_TRANSACTIONS: usize = 1024;

type Found = mpsc::Sender<Vec<SocketAddr>>;

pub struct Dht {
    commands: mpsc::Sender<Command>,
    task: AbortHandle,
    pub port: u16,
}

enum Command {
    Find { target: InfoHash, port: Option<u16>, found: Found },
    Meet(Vec<SocketAddr>),
    Nodes(oneshot::Sender<Vec<SocketAddr>>),
}

impl Dht {
    /// `known` nodes are from an earlier run.
    pub fn start(socket: UdpSocket, bootstrap: Arc<[String]>, known: Vec<SocketAddr>) -> Self {
        let (commands, receiver) = mpsc::channel(64);
        let port = socket.local_addr().map_or(0, |address| address.port());
        let task = Task::new(socket, bootstrap, known, commands.clone());
        Self { commands, task: tokio::spawn(task.run(receiver)).abort_handle(), port }
    }

    /// Looks for users with a torrent once, and tells others about `port`.
    pub async fn find(&self, target: InfoHash, port: Option<u16>, found: Found) {
        let _ = self.commands.send(Command::Find { target, port, found }).await;
    }

    pub fn meet(&self, node: SocketAddr) {
        let _ = self.commands.try_send(Command::Meet(vec![node]));
    }

    /// Reliable ones, to start with next time.
    pub async fn nodes(&self) -> Vec<SocketAddr> {
        let (sender, receiver) = oneshot::channel();
        let _ = self.commands.send(Command::Nodes(sender)).await;
        receiver.await.unwrap_or_default()
    }
}

impl Drop for Dht {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Debug, Clone)]
struct Node {
    id: Hash,
    address: SocketAddr,
    seen: Instant,
    failures: u8,
}

enum Purpose {
    Ping(Option<Hash>),
    Lookup { lookup: u32, address: SocketAddr },
    Announce,
}

struct Transaction {
    address: SocketAddr,
    purpose: Purpose,
    sent: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Progress {
    New,
    Asked,
    Answered,
    Failed,
}

struct Candidate {
    /// Unknown for those that only have an address.
    id: Option<Hash>,
    address: SocketAddr,
    progress: Progress,
    token: Option<Vec<u8>>,
}

struct Lookup {
    target: Hash,
    /// The closest first.
    candidates: Vec<Candidate>,
    port: Option<u16>,
    /// Missing if only nodes are of interest.
    found: Option<Found>,
}

struct Task {
    socket: UdpSocket,
    is_v4: bool,
    id: Hash,
    bootstrap: Arc<[String]>,
    known: Vec<SocketAddr>,
    commands: mpsc::Sender<Command>,
    buckets: Vec<Vec<Node>>,
    transactions: HashMap<u16, Transaction>,
    lookups: HashMap<u32, Lookup>,
    next_lookup: u32,
    /// Waits for the first nodes.
    waiting: Vec<(InfoHash, Option<u16>, Found)>,
    peers: HashMap<Hash, Vec<(SocketAddr, Instant)>>,
    secrets: [[u8; 8]; 2],
    secret_since: Instant,
    started: Instant,
    bootstrapped: Option<Instant>,
    queries: u32,
}

impl Task {
    fn new(
        socket: UdpSocket,
        bootstrap: Arc<[String]>,
        known: Vec<SocketAddr>,
        commands: mpsc::Sender<Command>,
    ) -> Self {
        let is_v4 = socket.local_addr().is_ok_and(|address| address.is_ipv4());
        Self {
            socket,
            is_v4,
            id: random::bytes(),
            bootstrap,
            known: known.into_iter().filter(|node| node.is_ipv4() == is_v4).collect(),
            commands,
            buckets: vec![Vec::new(); 160],
            transactions: HashMap::new(),
            lookups: HashMap::new(),
            next_lookup: 0,
            waiting: Vec::new(),
            peers: HashMap::new(),
            secrets: [random::bytes(), random::bytes()],
            secret_since: Instant::now(),
            started: Instant::now(),
            bootstrapped: None,
            queries: 0,
        }
    }

    async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        let mut ticks = interval(TICK);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut buffer = vec![0; 2048];
        loop {
            tokio::select! {
                received = self.socket.recv_from(&mut buffer) => match received {
                    Ok((length, from)) => self.receive(&buffer[..length], canonical(from)).await,
                    // Windows reports here that a node was not reachable.
                    Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
                },
                command = commands.recv() => match command {
                    Some(Command::Find { target, port, found }) => {
                        self.waiting.push((target, port, found));
                        self.start_waiting().await;
                    }
                    Some(Command::Meet(nodes)) => {
                        let is_v4 = self.is_v4;
                        for node in nodes.into_iter().filter(|node| node.is_ipv4() == is_v4) {
                            self.query(node, Purpose::Ping(None)).await;
                        }
                    }
                    Some(Command::Nodes(answer)) => {
                        let _ = answer.send(self.good_nodes().take(100).map(|node| node.address).collect());
                    }
                    None => return,
                },
                _ = ticks.tick() => self.tick().await,
            }
        }
    }

    async fn tick(&mut self) {
        self.queries = 0;
        let now = Instant::now();
        let late: Vec<u16> = self
            .transactions
            .iter()
            .filter(|(_, transaction)| now - transaction.sent > QUERY_TIMEOUT)
            .map(|(&number, _)| number)
            .collect();
        for number in late {
            let Some(transaction) = self.transactions.remove(&number) else { continue };
            self.failed(&transaction);
        }
        if now - self.secret_since > SECRET_LIFE {
            self.secrets = [random::bytes(), self.secrets[0]];
            self.secret_since = now;
            self.peers.retain(|_, peers| {
                peers.retain(|(_, since)| now - *since < PEER_LIFE);
                !peers.is_empty()
            });
        }
        let stale: Vec<(SocketAddr, Hash)> = self
            .buckets
            .iter()
            .flatten()
            .filter(|node| now - node.seen > STALE)
            .take(2)
            .map(|node| (node.address, node.id))
            .collect();
        for (address, id) in stale {
            self.query(address, Purpose::Ping(Some(id))).await;
        }
        if self.good_nodes().count() < K {
            self.bootstrap(now).await;
        }
        self.start_waiting().await;
        self.advance_lookups().await;
    }

    async fn bootstrap(&mut self, now: Instant) {
        // Less and less often without success, as there may be no network.
        let pause = (now - self.started).clamp(Duration::from_secs(5), Duration::from_secs(300));
        if self.bootstrapped.is_some_and(|last| now - last < pause) {
            return;
        }
        self.bootstrapped = Some(now);
        for node in std::mem::take(&mut self.known) {
            self.query(node, Purpose::Ping(None)).await;
        }
        let (hosts, commands) = (self.bootstrap.clone(), self.commands.downgrade());
        tokio::spawn(async move {
            for host in hosts.iter() {
                let Ok(addresses) = tokio::net::lookup_host(host.as_str()).await else { continue };
                let addresses = addresses.map(canonical).collect();
                let Some(commands) = commands.upgrade() else { return };
                let _ = commands.send(Command::Meet(addresses)).await;
            }
        });
        // Fills the table around our own ID.
        self.start_lookup(self.id, None, None);
    }

    async fn start_waiting(&mut self) {
        let is_ready = self.good_nodes().count() >= K
            || (self.good_nodes().next().is_some() && self.started.elapsed() > Duration::from_secs(3));
        if !is_ready || self.waiting.is_empty() {
            return;
        }
        for (target, port, found) in std::mem::take(&mut self.waiting) {
            self.start_lookup(target.0, port, Some(found));
        }
        self.advance_lookups().await;
    }

    fn start_lookup(&mut self, target: Hash, port: Option<u16>, found: Option<Found>) {
        let candidates = self.closest(&target, K * 2).into_iter().map(|node| Candidate {
            id: Some(node.id),
            address: node.address,
            progress: Progress::New,
            token: None,
        });
        let lookup = Lookup { target, candidates: candidates.collect(), port, found };
        self.next_lookup = self.next_lookup.wrapping_add(1);
        self.lookups.insert(self.next_lookup, lookup);
    }

    async fn advance_lookups(&mut self) {
        let numbers: Vec<u32> = self.lookups.keys().copied().collect();
        for number in numbers {
            self.advance(number).await;
        }
    }

    async fn advance(&mut self, number: u32) {
        let Some(lookup) = self.lookups.get_mut(&number) else { return };
        let in_flight = lookup.candidates.iter().filter(|node| node.progress == Progress::Asked).count();
        let usable = lookup.candidates.iter_mut().filter(|node| node.progress != Progress::Failed).take(K);
        let next: Vec<SocketAddr> = usable
            .filter(|node| node.progress == Progress::New)
            .take(PARALLEL.saturating_sub(in_flight))
            .map(|node| {
                node.progress = Progress::Asked;
                node.address
            })
            .collect();
        if next.is_empty() && in_flight == 0 {
            if let Some(lookup) = self.lookups.remove(&number) {
                self.conclude(lookup).await;
            }
            return;
        }
        for address in next {
            self.query(address, Purpose::Lookup { lookup: number, address }).await;
        }
    }

    /// Tells the closest nodes that we have the torrent, too.
    async fn conclude(&mut self, lookup: Lookup) {
        let Some(port) = lookup.port else { return };
        let answered =
            lookup.candidates.into_iter().filter(|node| node.progress == Progress::Answered).take(K);
        for node in answered {
            let Some(token) = node.token else { continue };
            let arguments = Dictionary::default()
                .with("id", &self.id[..])
                .with("implied_port", 0)
                .with("info_hash", &lookup.target[..])
                .with("port", i64::from(port))
                .with("token", &token[..]);
            let message = Some(("announce_peer", arguments.encode()));
            self.send_query(node.address, Purpose::Announce, message).await;
        }
    }

    async fn query(&mut self, address: SocketAddr, purpose: Purpose) {
        let own = Dictionary::default().with("id", &self.id[..]);
        let message = match &purpose {
            Purpose::Lookup { lookup, .. } => {
                let Some(lookup) = self.lookups.get(lookup) else { return };
                match lookup.found {
                    Some(_) => ("get_peers", own.with("info_hash", &lookup.target[..]).encode()),
                    None => ("find_node", own.with("target", &lookup.target[..]).encode()),
                }
            }
            // More useful than a ping, as the answer holds more nodes.
            Purpose::Ping(None) => ("find_node", own.with("target", &self.id[..]).encode()),
            _ => ("ping", own.encode()),
        };
        self.send_query(address, purpose, Some(message)).await;
    }

    async fn send_query(&mut self, address: SocketAddr, purpose: Purpose, message: Option<(&str, Vec<u8>)>) {
        let Some((name, arguments)) = message else { return };
        if self.transactions.len() >= MAX_TRANSACTIONS {
            return;
        }
        let number = loop {
            let number = u16::from_be_bytes(random::bytes());
            if !self.transactions.contains_key(&number) {
                break number;
            }
        };
        let arguments = bencode::parse(&arguments).expect("just encoded");
        let packet = Dictionary::default()
            .with("a", arguments)
            .with("q", name)
            .with("t", &number.to_be_bytes()[..])
            .with("y", "q")
            .encode();
        let transaction = Transaction { address, purpose, sent: Instant::now() };
        if self.socket.send_to(&packet, address).await.is_ok() {
            self.transactions.insert(number, transaction);
        } else {
            self.failed(&transaction);
        }
    }

    fn failed(&mut self, transaction: &Transaction) {
        match &transaction.purpose {
            Purpose::Lookup { lookup, address } => {
                let candidates = self.lookups.get_mut(lookup).map(|lookup| &mut lookup.candidates);
                if let Some(node) = candidates.into_iter().flatten().find(|node| node.address == *address) {
                    node.progress = Progress::Failed;
                }
            }
            Purpose::Ping(_) | Purpose::Announce => {}
        }
        for bucket in &mut self.buckets {
            if let Some(position) = bucket.iter().position(|node| node.address == transaction.address) {
                bucket[position].failures += 1;
                if bucket[position].failures > MAX_FAILURES {
                    bucket.remove(position);
                }
                return;
            }
        }
    }

    async fn receive(&mut self, packet: &[u8], from: SocketAddr) {
        let Some(message) = bencode::parse(packet) else { return };
        match message.bytes("y") {
            Some(b"r") => self.receive_answer(&message, from).await,
            Some(b"e") => {
                if let Some(transaction) = self.take_transaction(&message, from) {
                    self.failed(&transaction);
                }
            }
            Some(b"q") => {
                self.queries += 1;
                if self.queries <= MAX_QUERIES {
                    self.receive_query(&message, from).await;
                }
            }
            _ => {}
        }
    }

    fn take_transaction(&mut self, message: &Dictionary<'_>, from: SocketAddr) -> Option<Transaction> {
        let number = u16::from_be_bytes(message.bytes("t")?.try_into().ok()?);
        // Nobody else may answer.
        self.transactions.get(&number).filter(|transaction| transaction.address == from)?;
        self.transactions.remove(&number)
    }

    async fn receive_answer(&mut self, message: &Dictionary<'_>, from: SocketAddr) {
        let Some(transaction) = self.take_transaction(message, from) else { return };
        let Some(answer) = message.dictionary("r") else { return self.failed(&transaction) };
        let Some(id) = answer.bytes("id").and_then(|id| Hash::try_from(id).ok()) else {
            return self.failed(&transaction);
        };
        self.remember(id, from);
        let nodes = self.read_nodes(answer, from);
        match transaction.purpose {
            Purpose::Ping(expected) => {
                if let Some(expected) = expected.filter(|expected| *expected != id) {
                    self.buckets[bucket(&self.id, &expected)].retain(|node| node.id != expected);
                }
                for (_, address) in nodes.into_iter().take(K) {
                    if self.good_nodes().count() + self.transactions.len() < K * 6 {
                        self.query(address, Purpose::Ping(None)).await;
                    }
                }
                self.start_waiting().await;
            }
            Purpose::Lookup { lookup, address } => {
                let Some(entry) = self.lookups.get_mut(&lookup) else { return };
                if let Some(node) = entry.candidates.iter_mut().find(|node| node.address == address) {
                    node.id = Some(id);
                    node.progress = Progress::Answered;
                    node.token = answer.bytes("token").filter(|token| token.len() <= 64).map(<[u8]>::to_vec);
                }
                for (id, address) in nodes {
                    if !entry.candidates.iter().any(|node| node.address == address || node.id == Some(id)) {
                        entry.candidates.push(Candidate {
                            id: Some(id),
                            address,
                            progress: Progress::New,
                            token: None,
                        });
                    }
                }
                let target = entry.target;
                entry.candidates.sort_by_key(|node| node.id.map(|id| distance(&id, &target)));
                entry.candidates.truncate(MAX_CANDIDATES);
                let peers: Vec<SocketAddr> = answer
                    .list("values")
                    .unwrap_or_default()
                    .iter()
                    .filter_map(Value::bytes)
                    .flat_map(|peer| if peer.len() == 6 { compact_v4(peer) } else { compact_v6(peer) })
                    .filter(|peer| is_credible(*peer, from.ip()))
                    .collect();
                if let Some(found) = entry.found.as_ref().filter(|_| !peers.is_empty()) {
                    let _ = found.try_send(peers);
                }
                self.advance(lookup).await;
            }
            Purpose::Announce => {}
        }
    }

    fn read_nodes(&self, answer: &Dictionary<'_>, from: SocketAddr) -> Vec<(Hash, SocketAddr)> {
        let (key, size) = if self.is_v4 { ("nodes", 26) } else { ("nodes6", 38) };
        let read = |node: &[u8]| {
            let address = if self.is_v4 { compact_v4(&node[20..]) } else { compact_v6(&node[20..]) };
            Some((Hash::try_from(&node[..20]).ok()?, *address.first()?))
        };
        let nodes = answer.bytes(key).unwrap_or_default().chunks_exact(size).filter_map(read);
        nodes.filter(|(id, address)| *id != self.id && is_credible(*address, from.ip())).take(K * 2).collect()
    }

    async fn receive_query(&mut self, message: &Dictionary<'_>, from: SocketAddr) {
        let (Some(transaction), Some(arguments)) = (message.bytes("t"), message.dictionary("a")) else {
            return;
        };
        let hash = |key| arguments.bytes(key).and_then(|hash| Hash::try_from(hash).ok());
        let Some(id) = hash("id") else { return };
        let nodes = |task: &Self, target: &Hash| {
            let nodes = task.closest(target, K).into_iter();
            nodes.flat_map(|node| [&node.id[..], &compact(&[node.address])].concat()).collect::<Vec<u8>>()
        };
        let own = self.id;
        let answer = Dictionary::default().with("id", &own[..]);
        let key = if self.is_v4 { "nodes" } else { "nodes6" };
        let (token, compacted, values);
        let answer = match message.bytes("q") {
            Some(b"ping") => answer,
            Some(b"find_node") => {
                let Some(target) = hash("target") else { return };
                compacted = nodes(self, &target);
                answer.with(key, &compacted[..])
            }
            Some(b"get_peers") => {
                let Some(target) = hash("info_hash") else { return };
                compacted = nodes(self, &target);
                token = self.token(from.ip(), 0);
                let answer = answer.with(key, &compacted[..]).with("token", &token[..]);
                let peers = self.peers.get(&target).into_iter().flatten();
                values = peers.rev().take(MAX_VALUES).map(|(peer, _)| compact(&[*peer])).collect::<Vec<_>>();
                match values.is_empty() {
                    true => answer,
                    false => answer
                        .with("values", Value::List(values.iter().map(|peer| peer[..].into()).collect())),
                }
            }
            Some(b"announce_peer") => {
                let Some(target) = hash("info_hash") else { return };
                let token = arguments.bytes("token").unwrap_or_default();
                if ![0, 1].iter().any(|&age| self.token(from.ip(), age) == token) {
                    return;
                }
                let port = match arguments.integer("implied_port") {
                    Some(1) => from.port(),
                    _ => arguments.integer("port").and_then(|port| u16::try_from(port).ok()).unwrap_or(0),
                };
                self.store(target, SocketAddr::new(from.ip(), port));
                answer
            }
            _ => return,
        };
        let packet = Dictionary::default().with("r", answer).with("t", transaction).with("y", "r").encode();
        let _ = self.socket.send_to(&packet, from).await;
        // Read-only nodes do not want to be asked.
        let has_room = self.buckets[bucket(&self.id, &id)].len() < K;
        let is_known = self.buckets.iter().flatten().any(|node| node.address == from);
        if has_room && !is_known && message.integer("ro") != Some(1) {
            self.query(from, Purpose::Ping(Some(id))).await;
        }
    }

    fn token(&self, ip: IpAddr, age: usize) -> Vec<u8> {
        let mut hasher = Sha1::new();
        hasher.update(self.secrets[age]);
        match ip {
            IpAddr::V4(ip) => hasher.update(ip.octets()),
            IpAddr::V6(ip) => hasher.update(ip.octets()),
        }
        hasher.finalize()[..8].to_vec()
    }

    fn store(&mut self, target: Hash, peer: SocketAddr) {
        let is_known = self.peers.contains_key(&target);
        if peer.port() == 0 || (!is_known && self.peers.len() >= MAX_HASHES) {
            return;
        }
        let peers = self.peers.entry(target).or_default();
        peers.retain(|(other, _)| *other != peer);
        if peers.len() >= MAX_PEERS {
            peers.remove(0);
        }
        peers.push((peer, Instant::now()));
    }

    /// Only nodes that have answered get here.
    fn remember(&mut self, id: Hash, address: SocketAddr) {
        if id == self.id {
            return;
        }
        let bucket = &mut self.buckets[bucket(&self.id, &id)];
        let now = Instant::now();
        if let Some(node) = bucket.iter_mut().find(|node| node.id == id) {
            // Another address with the same ID may be an attempt to take its place.
            if node.address == address {
                (node.seen, node.failures) = (now, 0);
            }
            return;
        }
        let node = Node { id, address, seen: now, failures: 0 };
        if bucket.len() < K {
            bucket.push(node);
        } else if let Some(bad) = bucket.iter_mut().find(|node| node.failures > 0) {
            *bad = node;
        }
    }

    fn good_nodes(&self) -> impl Iterator<Item = &Node> {
        self.buckets.iter().flatten().filter(|node| node.failures == 0)
    }

    fn closest(&self, target: &Hash, count: usize) -> Vec<Node> {
        let mut nodes: Vec<&Node> = self.good_nodes().collect();
        nodes.sort_by_key(|node| distance(&node.id, target));
        nodes.into_iter().take(count).cloned().collect()
    }
}

fn distance(a: &Hash, b: &Hash) -> Hash {
    std::array::from_fn(|index| a[index] ^ b[index])
}

/// By the number of leading bits that both have in common.
fn bucket(own: &Hash, other: &Hash) -> usize {
    let distance = distance(own, other);
    let zeros = distance.iter().take_while(|byte| **byte == 0).count();
    match distance.get(zeros) {
        Some(byte) => zeros * 8 + byte.leading_zeros() as usize,
        None => 159,
    }
}

/// Feeds packets to a node, as if they had been asked for.
#[cfg(any(test, feature = "fuzzing"))]
pub async fn receive_anything(data: &[u8]) {
    let socket = UdpSocket::bind("127.0.0.1:0").await.expect("a free port");
    let (commands, _receiver) = mpsc::channel(8);
    let mut task = Task::new(socket, Arc::new([]), Vec::new(), commands);
    let from = task.socket.local_addr().expect("a bound socket");
    let (found, _peers) = mpsc::channel(64);
    for (round, packet) in data.split(|byte| *byte == 0xff).enumerate() {
        task.start_lookup([7; 20], Some(6881), Some(found.clone()));
        let purpose = match round % 3 {
            0 => Purpose::Lookup { lookup: task.next_lookup, address: from },
            1 => Purpose::Ping(Some([9; 20])),
            _ => Purpose::Announce,
        };
        let asked = bencode::parse(packet).and_then(|message| message.bytes("t")?.try_into().ok());
        if let Some(number) = asked.map(u16::from_be_bytes) {
            task.transactions.insert(number, Transaction { address: from, purpose, sent: Instant::now() });
        }
        task.queries = 0;
        task.receive(packet, from).await;
        task.advance_lookups().await;
    }
    assert!(task.transactions.len() <= MAX_TRANSACTIONS + data.len());
    assert!(task.peers.len() <= MAX_HASHES && task.peers.values().all(|peers| peers.len() <= MAX_PEERS));
    assert!(task.lookups.values().all(|lookup| lookup.candidates.len() <= MAX_CANDIDATES));
    assert!(task.buckets.iter().all(|bucket| bucket.len() <= K));
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn node(bootstrap: &[&Dht]) -> Dht {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let bootstrap = bootstrap.iter().map(|dht| format!("127.0.0.1:{}", dht.port)).collect();
        Dht::start(socket, bootstrap, Vec::new())
    }

    #[test]
    fn buckets_follow_the_common_bits() {
        let own = [0; 20];
        let mut other = own;
        assert_eq!(bucket(&own, &other), 159);
        other[19] = 1;
        assert_eq!(bucket(&own, &other), 159);
        other[1] = 0x10;
        assert_eq!(bucket(&own, &other), 11);
        other[0] = 0x80;
        assert_eq!(bucket(&own, &other), 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn users_find_each_other() {
        let first = node(&[]).await;
        let mut nodes = Vec::new();
        for _ in 0..12 {
            nodes.push(node(&[&first]).await);
        }
        let target = InfoHash(random::bytes());
        let (found, mut peers) = mpsc::channel(16);
        nodes[3].find(target, Some(7777), found.clone()).await;
        // The other one may look before the first has announced itself.
        let looked = async {
            loop {
                nodes[9].find(target, None, found.clone()).await;
                if let Ok(Some(peers)) = tokio::time::timeout(Duration::from_secs(1), peers.recv()).await {
                    return peers;
                }
            }
        };
        let peers = tokio::time::timeout(Duration::from_secs(20), looked).await.unwrap();
        assert_eq!(peers, ["127.0.0.1:7777".parse().unwrap()]);
        assert!(nodes[9].nodes().await.len() >= 2);
    }

    #[tokio::test]
    async fn answers_come_only_from_those_who_were_asked() {
        let dht = node(&[]).await;
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.connect(("127.0.0.1", dht.port)).await.unwrap();
        let ask = async |packet: &[u8]| {
            client.send(packet).await.unwrap();
            let mut buffer = vec![0; 2048];
            let received = tokio::time::timeout(Duration::from_millis(300), client.recv(&mut buffer)).await;
            received.ok().map(|length| buffer[..length.unwrap()].to_vec())
        };
        let ping = b"d1:ad2:id20:abcdefghij0123456789e1:q4:ping1:t2:aa1:y1:qe";
        let answer = ask(ping).await.unwrap();
        let answer = bencode::parse(&answer).unwrap();
        assert!(matches!(answer.bytes("y"), Some(b"r" | b"q")));
        // Without a valid token nobody is registered.
        let forged = b"d1:ad2:id20:abcdefghij01234567899:info_hash20:mnopqrstuvwxyz1234564:porti1e5:token2:xxe1:q13:announce_peer1:t2:ab1:y1:qe";
        let answer = ask(forged).await;
        assert!(answer.is_none_or(|answer| bencode::parse(&answer).unwrap().bytes("y") != Some(b"r")));
        for nonsense in [&b"x"[..], b"de", b"d1:y1:qe", b"d1:y1:r1:t2:aa1:rdee", &[0; 1500]] {
            client.send(nonsense).await.unwrap();
        }
        assert!(dht.nodes().await.is_empty());
    }
}
