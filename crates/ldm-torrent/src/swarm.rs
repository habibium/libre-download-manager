//! Runs one torrent: whom to talk to, whom to ask for what, whom to send something.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use ldm_engine::types::Peer as PeerInfo;
use ldm_engine::{
    RunningTorrent, TorrentHost, TorrentInsight, TorrentJob, TorrentNumbers, TorrentOutcome, TorrentPhase,
    TorrentTraffic, files,
};
use tokio::net::TcpStream;
use tokio::sync::{OwnedSemaphorePermit, mpsc, watch};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::{Instant, MissedTickBehavior, interval};

use crate::address::{household, is_credible};
use crate::bitfield::Bitfield;
use crate::discovery::{self, Account, Discovery, Found};
use crate::disk::{Disk, Done, Job, blocking};
use crate::metainfo::{BLOCK, Metainfo};
use crate::network::{Caller, MAX_PEERS, Network};
use crate::peer::{Conversation, Event, Events, Link, MAX_REQUESTS, call};
use crate::picker::{Block, Candidate, Passed, PeerId, Picker, UNKNOWN};
use crate::storage::{Storage, digest};
use crate::turn::{Rank, Volunteer};
use crate::wire::{Handshake, Introduction, METADATA, Message, PEX, Request, pex_message};
use crate::{CLIENT, random};

const IS_PHONE: bool = cfg!(any(target_os = "android", target_os = "ios"));
/// Most addresses that go around are of users who have left or cannot be called.
const MAX_CONNECTING: usize = if IS_PHONE { 20 } else { 60 };
/// Of those who are of no use, when all places are taken.
const MAX_REPLACED: usize = 3;
const MAX_KNOWN: usize = 2000;
/// For the next start.
const MAX_REMEMBERED: usize = 100;
const MAX_BANNED: usize = 1000;
/// Several users may share an address, but nobody needs so many liars at the same one.
const MAX_LIARS: usize = 3;
/// Blocks of wrong pieces for which it is still open who has sent what is wrong.
const MAX_EVIDENCE: usize = 1 << 18;
const MAX_FAILURES: u32 = 5;
const RETRY: Duration = Duration::from_secs(30);
/// Of users who get something from us at the same time.
const UPLOAD_SLOTS: usize = 8;
const CHOKE_INTERVAL: Duration = Duration::from_secs(10);
/// How often somebody new gets a chance to prove himself, in rounds.
const LUCKY_ROUNDS: u32 = 3;
/// Blocks that one user is asked for in advance.
const FIRST_WINDOW: f64 = 8.0;
const MAX_WINDOW: f64 = 500.0;
/// Seconds of data to be on the way.
const PIPELINE: f64 = 2.5;
/// Somebody who does not deliver for so long is asked for less.
const SNUBBED: Duration = Duration::from_secs(30);
/// Before they are asked again. What they are in the middle of may still arrive until then, and would
/// come twice otherwise.
const REST: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_secs(1);
/// Whoever is of no use for so long gives way to others.
const USELESS: Duration = Duration::from_secs(90);
/// The same if they do not even want anything, and neither do we.
const IDLE: Duration = Duration::from_secs(10);
/// Between two lists of other users.
const PEX_INTERVAL: Duration = Duration::from_secs(60);
const PEX_ROUNDS: u32 = 6;
const MAX_PEX: usize = 50;
/// Messages that cost us more than those who send them: so many at once, and per second.
const MAX_FUSS: u32 = 100;
const CALM: u32 = 2;
/// Events that are dealt with before their consequences.
const MAX_EVENTS: usize = 32;
/// Bytes checked in one go, between two looks at whether to stop.
const CHECK_STEP: u64 = 32 * 1024 * 1024;
const SHOWN_PEERS: usize = 100;
const NOT_CHECKING: u64 = u64::MAX;

/// The view that the engine has of a running torrent.
pub struct Running {
    meta: Arc<Metainfo>,
    storage: OnceLock<Arc<Storage>>,
    /// Until the storage is open.
    before: (TorrentInsight, (u64, u64)),
    links: Mutex<HashMap<PeerId, Arc<Link>>>,
    /// Bytes compared so far, or `NOT_CHECKING`.
    checked: AtomicU64,
    sources: AtomicU32,
    known: AtomicU32,
    problem: Mutex<Option<String>>,
    selection: watch::Sender<Option<Vec<u32>>>,
    max_sources: AtomicU32,
}

impl Running {
    pub fn new(meta: Arc<Metainfo>, job: &TorrentJob) -> Arc<Self> {
        Arc::new(Self {
            before: Storage::describe(&meta, &job.place),
            meta,
            storage: OnceLock::new(),
            links: Mutex::default(),
            checked: AtomicU64::new(NOT_CHECKING),
            sources: AtomicU32::new(0),
            known: AtomicU32::new(0),
            problem: Mutex::default(),
            selection: watch::Sender::new(None),
            max_sources: AtomicU32::new(u32::MAX),
        })
    }
}

impl RunningTorrent for Running {
    fn numbers(&self) -> TorrentNumbers {
        let (downloaded, total) = self.storage.get().map_or(self.before.1, |storage| storage.progress());
        let downloaded = match self.checked.load(Ordering::Relaxed) {
            NOT_CHECKING => downloaded,
            checked => checked.min(total),
        };
        TorrentNumbers {
            downloaded,
            total,
            peers: self.links.lock().unwrap().len() as u32,
            sources: self.sources.load(Ordering::Relaxed),
            problem: self.problem.lock().unwrap().clone(),
        }
    }

    fn insight(&self) -> TorrentInsight {
        let Some(storage) = self.storage.get() else { return self.before.0.clone() };
        let (map, downloaded) = storage.map_and_files();
        let mut peers: Vec<PeerInfo> = {
            let links = self.links.lock().unwrap();
            let describe = |link: &Arc<Link>| PeerInfo {
                address: link.address.to_string(),
                client: link.client.lock().unwrap().clone(),
                speed: link.speed.load(Ordering::Relaxed),
                upload_speed: link.upload_speed.load(Ordering::Relaxed),
                progress: f64::from(link.pieces.load(Ordering::Relaxed)) / f64::from(self.meta.pieces()),
            };
            links.values().map(describe).collect()
        };
        peers.sort_by_key(|peer| std::cmp::Reverse((peer.speed + peer.upload_speed, peer.address.clone())));
        peers.truncate(SHOWN_PEERS);
        TorrentInsight { map, downloaded, peers, known_peers: self.known.load(Ordering::Relaxed) }
    }

    fn select(&self, files: Vec<u32>) {
        self.selection.send_replace(Some(files));
    }

    fn limit_sources(&self, count: u32) {
        self.max_sources.store(count, Ordering::Relaxed);
    }
}

/// Another user with a connection.
struct Peer {
    link: Arc<Link>,
    since: Instant,
    /// Closes the connection.
    conversation: Option<AbortHandle>,
    id: [u8; 20],
    pieces: Bitfield,
    /// What we wait for.
    asked: HashSet<Block>,
    is_choking: bool,
    is_interested: bool,
    /// Whether we have said that we want something.
    is_interesting: bool,
    window: f64,
    is_accelerating: bool,
    limit: f64,
    last_data: Instant,
    is_snubbed: bool,
    useful_since: Instant,
    speed: f64,
    upload_speed: f64,
    received: u64,
    sent: u64,
    /// Has sent a part of a good piece.
    is_proven: bool,
    /// See [`Candidate::is_dry`].
    is_dry: bool,
    /// Has refused something or was silent, and is not asked again before.
    rests_until: Option<Instant>,
    fuss: u32,
    /// Where others can reach them.
    door: Option<SocketAddr>,
    told: HashSet<SocketAddr>,
    last_gossip: u32,
    last_pex: Option<Instant>,
}

/// Somebody who might have something.
struct Known {
    failures: u32,
    next_try: Instant,
    is_busy: bool,
    is_seed: bool,
}

/// What was sent for a piece that was wrong. Whoever is to blame turns out when it is right.
#[derive(Default)]
struct Case {
    /// Who has sent something for which block, with its digest.
    claims: BTreeSet<(u32, PeerId, u64)>,
    /// They may have left by then.
    addresses: HashMap<PeerId, Address>,
}

#[derive(Clone, Copy)]
struct Address {
    ip: IpAddr,
    /// Where others can reach them.
    door: Option<SocketAddr>,
}

/// Of somebody whom we have called.
type Answer = (TcpStream, Handshake, OwnedSemaphorePermit);

pub struct Swarm {
    meta: Arc<Metainfo>,
    storage: Arc<Storage>,
    running: Arc<Running>,
    host: Arc<dyn TorrentHost>,
    traffic: Arc<TorrentTraffic>,
    network: Arc<Network>,
    account: Arc<Account>,
    uploaded_before: u64,
    disk: Disk,
    discovery: Discovery,
    picker: Picker,
    have: Bitfield,
    wanted: Bitfield,
    is_complete: bool,
    phase: TorrentPhase,
    lonely_since: Instant,
    peers: HashMap<PeerId, Peer>,
    next_id: PeerId,
    known: HashMap<SocketAddr, Known>,
    /// Proven liars, by the ports that they listen on, or 0.
    banned: HashMap<IpAddr, Vec<u16>>,
    cases: BTreeMap<u32, Case>,
    calls: JoinSet<(SocketAddr, Option<Answer>)>,
    conversations: JoinSet<()>,
    events: Events,
    /// Pieces that others have not heard of yet.
    news: Vec<u32>,
    round: u32,
    lucky: Option<PeerId>,
    /// To be let go. That concerns others, who may have to go as well, so it must not happen while
    /// something else is under way.
    leaving: Vec<PeerId>,
    /// To be asked for more.
    hungry: BTreeSet<PeerId>,
    /// Pieces of which somebody else may take over a part.
    released: BTreeSet<u32>,
    /// Somebody new wants something from us.
    has_newcomer: bool,
}

/// Until told to stop, or until the disk makes trouble.
pub async fn run(
    meta: Arc<Metainfo>,
    running: Arc<Running>,
    network: Arc<Network>,
    mut job: TorrentJob,
) -> TorrentOutcome {
    let place = job.place.clone();
    let opening = {
        let (meta, host) = (meta.clone(), job.host.clone());
        blocking(move || Storage::open(meta, &place, &*host)).await
    };
    let (storage, doubts) = match opening {
        Ok((storage, doubts)) => (Arc::new(storage), doubts),
        Err(error) => return TorrentOutcome::Failed(files::disk_error(&error)),
    };
    let _ = running.storage.set(storage.clone());
    let checked = check(&meta, &storage, doubts, &job, &running.checked).await;
    running.checked.store(NOT_CHECKING, Ordering::Relaxed);
    // While doubts remain, the older state has to stay as it is.
    match checked {
        Ok(true) => {}
        Ok(false) => return TorrentOutcome::Stopped,
        Err(error) => return TorrentOutcome::Failed(files::disk_error(&error)),
    }
    if job.only_seed && !storage.is_complete() {
        return TorrentOutcome::Failed("the files are not at their place any more".into());
    }
    let mut stop = job.stop.clone();
    let disk = Disk::start(meta.clone(), storage.clone(), job.host.clone());
    let swarm = Swarm::start(meta, storage, running.clone(), network, &job, disk);
    let (mut swarm, channels) = swarm;
    let failure = tokio::select! {
        _ = stop.wait_for(|stop| *stop) => None,
        failure = swarm.work(channels, &mut job.peers) => Some(failure),
    };
    running.links.lock().unwrap().clear();
    running.sources.store(0, Ordering::Relaxed);
    swarm.settle();
    swarm.storage.remember_peers(swarm.best_peers());
    let Swarm { disk, discovery, mut conversations, mut calls, .. } = swarm;
    calls.abort_all();
    conversations.abort_all();
    let (closed, ()) = tokio::join!(disk.finish(), discovery.say_goodbye());
    match (failure, closed) {
        (Some(message), _) => TorrentOutcome::Failed(message),
        (None, Err(error)) => TorrentOutcome::Failed(files::disk_error(&error)),
        (None, Ok(())) => TorrentOutcome::Stopped,
    }
}

/// Looks at what cannot be trusted. `false` if it was interrupted.
async fn check(
    meta: &Metainfo,
    storage: &Arc<Storage>,
    doubts: Vec<u32>,
    job: &TorrentJob,
    checked: &AtomicU64,
) -> io::Result<bool> {
    if !doubts.is_empty() {
        job.host.enter(TorrentPhase::Checking);
    }
    let step = (CHECK_STEP / u64::from(meta.piece_length)).max(1) as usize;
    let mut done = 0;
    for some in doubts.chunks(step) {
        checked.store(done, Ordering::Relaxed);
        done += some.iter().map(|&piece| u64::from(meta.piece_size(piece))).sum::<u64>();
        if *job.stop.borrow() {
            return Ok(false);
        }
        let (storage, some) = (storage.clone(), some.to_vec());
        blocking(move || some.into_iter().try_for_each(|piece| storage.check(piece).map(|_| ()))).await?;
    }
    storage.accept();
    Ok(true)
}

pub struct Channels {
    events: mpsc::Receiver<(PeerId, Event)>,
    done: mpsc::UnboundedReceiver<Done>,
    found: mpsc::Receiver<Vec<SocketAddr>>,
    callers: mpsc::Receiver<Caller>,
    selection: watch::Receiver<Option<Vec<u32>>>,
}

impl Swarm {
    fn start(
        meta: Arc<Metainfo>,
        storage: Arc<Storage>,
        running: Arc<Running>,
        network: Arc<Network>,
        job: &TorrentJob,
        (disk, done): (Disk, mpsc::UnboundedReceiver<Done>),
    ) -> (Self, Channels) {
        let (events, event_receiver) = mpsc::channel(256);
        let (found, found_receiver) = mpsc::channel(64);
        let account = Arc::new(Account::default());
        account.uploaded.store(job.uploaded, Ordering::Relaxed);
        let is_complete = storage.is_complete();
        let (stored, total) = storage.progress();
        account.left.store(total - stored, Ordering::Relaxed);
        let request = discovery::Request {
            hash: meta.info_hash,
            trackers: meta.trackers.clone(),
            is_private: meta.is_private,
            account: account.clone(),
            is_complete,
            is_quiet: false,
        };
        let found = Found { by_trackers: found.clone(), by_others: found };
        let callers = network.answer(meta.info_hash, !is_complete);
        let discovery = Discovery::start(network.clone(), request, found);
        let mut selection = running.selection.subscribe();
        // The place in the job may be older than the last wish.
        selection.mark_changed();
        let mut swarm = Self {
            have: storage.have(),
            wanted: storage.wanted(),
            picker: Picker::new(&meta),
            host: job.host.clone(),
            traffic: job.traffic.clone(),
            uploaded_before: job.uploaded,
            phase: TorrentPhase::Checking,
            lonely_since: Instant::now(),
            peers: HashMap::new(),
            next_id: UNKNOWN + 1,
            known: HashMap::new(),
            banned: HashMap::new(),
            cases: BTreeMap::new(),
            calls: JoinSet::new(),
            conversations: JoinSet::new(),
            news: Vec::new(),
            round: 0,
            lucky: None,
            leaving: Vec::new(),
            hungry: BTreeSet::new(),
            released: BTreeSet::new(),
            has_newcomer: false,
            meta,
            storage,
            running,
            network,
            account,
            disk,
            discovery,
            is_complete,
            events,
        };
        swarm.picker.want(&swarm.meta, &swarm.wanted, &swarm.storage.partial());
        swarm.enter(if is_complete { TorrentPhase::Complete } else { TorrentPhase::Connecting });
        (swarm, Channels { events: event_receiver, done, found: found_receiver, callers, selection })
    }

    /// Only ends with an error.
    async fn work(&mut self, channels: Channels, peers: &mut Vec<SocketAddr>) -> String {
        let Channels { mut events, mut done, mut found, mut callers, mut selection } = channels;
        self.learn(self.storage.peers());
        self.learn(std::mem::take(peers));
        let mut seconds = interval(TICK);
        seconds.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut news = interval(Duration::from_millis(250));
        news.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut chokes = interval(CHOKE_INTERVAL);
        chokes.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut heard = Vec::with_capacity(MAX_EVENTS);
        loop {
            self.follow_up();
            tokio::select! {
                1.. = events.recv_many(&mut heard, MAX_EVENTS) => {
                    heard.drain(..).for_each(|(id, event)| self.hear(id, event));
                }
                Some(done) = done.recv() => match done {
                    Done::Piece { piece, is_good, digests } => self.judge(piece, is_good, digests),
                    Done::Changed => self.start_over(),
                    Done::Saved => {
                        // Goes to the disk with the next change.
                        self.storage.remember_peers(self.best_peers());
                        self.look_for_completion();
                    }
                    Done::Failed(error) => return files::disk_error(&error),
                },
                Some(peers) = found.recv() => self.learn(peers),
                Some(caller) = callers.recv() => self.welcome(caller),
                Some(call) = self.calls.join_next(), if !self.calls.is_empty() => {
                    if let Ok((address, answer)) = call {
                        self.called(address, answer);
                    }
                }
                Some(_) = self.conversations.join_next(), if !self.conversations.is_empty() => {}
                Ok(()) = selection.changed() => {
                    if let Some(files) = selection.borrow_and_update().clone() {
                        self.disk.send(Job::Select(files));
                    }
                }
                _ = seconds.tick() => self.tick(),
                _ = news.tick(), if !self.news.is_empty() => self.spread_news(),
                _ = chokes.tick() => self.choose_whom_to_serve(true),
            }
        }
    }

    fn enter(&mut self, phase: TorrentPhase) {
        if self.phase != phase {
            self.phase = phase;
            self.host.enter(phase);
        }
    }

    fn learn(&mut self, peers: Vec<SocketAddr>) {
        for address in peers {
            if self.is_banned(address, false) || self.known.contains_key(&address) {
                continue;
            }
            // Whoever names thousands that do not exist must not keep out the others.
            let mut failed = self.known.iter().filter(|(_, known)| known.failures > 0 && !known.is_busy);
            if self.known.len() >= MAX_KNOWN {
                let Some(failed) = failed.next().map(|(address, _)| *address) else { break };
                self.known.remove(&failed);
            }
            self.known.entry(address).or_insert(Known {
                failures: 0,
                next_try: Instant::now(),
                is_busy: false,
                is_seed: false,
            });
        }
        self.running.known.store(self.known.len() as u32, Ordering::Relaxed);
        self.call_more();
    }

    fn handshake(&self) -> Handshake {
        Handshake {
            info_hash: self.meta.info_hash,
            peer_id: self.network.peer_id,
            has_extensions: true,
            is_fast: true,
            has_dht: !self.meta.is_private,
        }
    }

    fn call_more(&mut self) {
        let now = Instant::now();
        let most = if self.has_place(false) {
            MAX_CONNECTING
        } else if self.peers.values().any(|peer| peer.is_dispensable(now)) {
            MAX_REPLACED
        } else {
            0
        };
        let room = most.saturating_sub(self.calls.len());
        if room == 0 {
            return;
        }
        let mut next: Vec<(u32, SocketAddr)> = self
            .known
            .iter()
            .filter(|(_, known)| {
                !known.is_busy && known.next_try <= now && !(self.is_complete && known.is_seed)
            })
            .map(|(address, known)| (known.failures, *address))
            .collect();
        next.sort_unstable_by_key(|(failures, _)| *failures);
        for (_, address) in next.into_iter().take(room) {
            let Ok(permit) = self.network.connections.clone().try_acquire_owned() else { return };
            if let Some(known) = self.known.get_mut(&address) {
                known.is_busy = true;
            }
            let handshake = self.handshake();
            self.calls.spawn(async move {
                let answer = call(address, handshake).await.ok();
                (address, answer.map(|(stream, handshake)| (stream, handshake, permit)))
            });
        }
    }

    fn called(&mut self, address: SocketAddr, answer: Option<Answer>) {
        let is_met = answer.is_some_and(|(stream, handshake, permit)| {
            self.meet(Caller { stream, address, handshake, permit }, false)
        });
        if !is_met {
            self.set_free(address, true);
        }
        self.call_more();
    }

    /// May be called again after a while.
    fn set_free(&mut self, address: SocketAddr, has_failed: bool) {
        let Some(known) = self.known.get_mut(&address) else { return };
        known.is_busy = false;
        known.failures = if has_failed { known.failures + 1 } else { 0 };
        known.next_try = Instant::now() + RETRY * 2u32.pow(known.failures.min(6));
        if known.failures >= MAX_FAILURES {
            self.known.remove(&address);
        }
    }

    fn welcome(&mut self, caller: Caller) {
        self.meet(caller, true);
    }

    /// Whether the conversation has begun.
    fn meet(&mut self, caller: Caller, is_incoming: bool) -> bool {
        let Caller { stream, address, handshake, permit } = caller;
        let Some((link, messages)) = self.admit(address, &handshake, is_incoming) else { return false };
        let id = link.id;
        let conversation = Conversation {
            link,
            meta: self.meta.clone(),
            storage: self.storage.clone(),
            traffic: self.traffic.clone(),
            buffered: self.network.buffered.clone(),
            events: self.events.clone(),
        };
        let conversation = self.conversations.spawn(async move {
            conversation.run(stream, messages).await;
            drop(permit);
        });
        if let Some(peer) = self.peers.get_mut(&id) {
            peer.conversation = Some(conversation);
        }
        true
    }

    /// Also returns what is to be sent to them. `None` if they are not welcome.
    fn admit(
        &mut self,
        address: SocketAddr,
        handshake: &Handshake,
        is_incoming: bool,
    ) -> Option<(Arc<Link>, mpsc::Receiver<Vec<u8>>)> {
        let is_unwanted = self.is_banned(address, is_incoming)
            || self.peers.values().any(|peer| peer.id == handshake.peer_id)
            || !self.make_place(address.ip(), is_incoming);
        if is_unwanted {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        let (link, messages) = Link::new(id, address, is_incoming, handshake.is_fast, &handshake.peer_id);
        let mut greeting = if is_incoming { self.handshake().encode().to_vec() } else { Vec::new() };
        self.introduce(handshake, &mut greeting);
        let _ = link.send_bytes(greeting);
        self.running.links.lock().unwrap().insert(id, link.clone());
        let now = Instant::now();
        self.peers.insert(
            id,
            Peer {
                link: link.clone(),
                since: now,
                conversation: None,
                id: handshake.peer_id,
                pieces: Bitfield::new(self.meta.pieces()),
                asked: HashSet::new(),
                is_choking: true,
                is_interested: false,
                is_interesting: false,
                window: FIRST_WINDOW,
                is_accelerating: true,
                limit: MAX_WINDOW,
                last_data: now,
                is_snubbed: false,
                useful_since: now,
                speed: 0.0,
                upload_speed: 0.0,
                received: 0,
                sent: 0,
                is_proven: false,
                is_dry: false,
                rests_until: None,
                fuss: 0,
                door: (!is_incoming).then_some(address),
                told: HashSet::new(),
                last_gossip: self.round.wrapping_sub(PEX_ROUNDS - 1),
                last_pex: None,
            },
        );
        if !self.is_complete {
            self.enter(TorrentPhase::Downloading);
        }
        Some((link, messages))
    }

    fn has_place(&self, is_incoming: bool) -> bool {
        let places = self.network.places(!self.is_complete);
        let staying = || self.peers.iter().filter(|(id, _)| !self.leaving.contains(id));
        // Some are only for those whom we call, or strangers could take them all.
        let callers = || staying().filter(|(_, peer)| peer.link.is_incoming).count();
        staying().count() < places && (!is_incoming || callers() < places - places / 4)
    }

    /// Whether there is a place for somebody new, if need be that of somebody who is of no use.
    fn make_place(&mut self, ip: IpAddr, is_incoming: bool) -> bool {
        let home = household(ip);
        let neighbours = self.peers.values().filter(|peer| peer.home() == home);
        // Several users may share an address, but not all of them.
        let most = (self.network.places(!self.is_complete) / 5).max(4);
        if neighbours.clone().filter(|peer| peer.link.is_incoming == is_incoming).count() >= most {
            return false;
        }
        if self.has_place(is_incoming) {
            return true;
        }
        let (neighbours, now) = (neighbours.count(), Instant::now());
        let has_place = self.has_place(false);
        let least = self.least_useful().into_iter().find(|(id, from_there)| {
            let is_fair = *from_there > neighbours && !self.leaving.contains(id);
            let peer = self.peers.get(id).filter(|peer| is_fair && peer.is_dispensable(now));
            // Another caller, if only callers have too many places.
            peer.is_some_and(|peer| peer.link.is_incoming || !has_place)
        });
        self.leaving.extend(least.map(|(id, _)| id));
        least.is_some()
    }

    /// Everybody, beginning with those who should go first when places are scarce, and how many there
    /// are at the same address.
    fn least_useful(&self) -> Vec<(PeerId, usize)> {
        let mut homes: HashMap<IpAddr, usize> = HashMap::new();
        self.peers.values().for_each(|peer| *homes.entry(peer.home()).or_default() += 1);
        let rank = |(&id, peer): (&PeerId, &Peer)| {
            let is_busy = peer.is_source() || peer.is_served();
            let speed = (peer.speed + peer.upload_speed) as u64;
            let neighbours = homes.get(&peer.home()).copied().unwrap_or_default();
            (
                (peer.wants_something(), is_busy, Reverse(neighbours), speed, peer.useful_since),
                (id, neighbours),
            )
        };
        let mut ranking: Vec<_> = self.peers.iter().map(rank).collect();
        ranking.sort_unstable();
        ranking.into_iter().map(|(_, peer)| peer).collect()
    }

    /// Whoever calls us shows only their address, not which of several users behind it they are.
    fn is_banned(&self, address: SocketAddr, is_incoming: bool) -> bool {
        self.banned
            .get(&address.ip())
            .is_some_and(|doors| is_incoming || doors.len() >= MAX_LIARS || doors.contains(&address.port()))
    }

    /// The consequences of what has just happened. In rounds, as letting somebody go may concern
    /// everybody else, and strangers choose how many leave at once.
    fn follow_up(&mut self) {
        if std::mem::take(&mut self.has_newcomer) {
            self.choose_whom_to_serve(false);
        }
        loop {
            for id in std::mem::take(&mut self.leaving) {
                self.part(id);
            }
            self.pass_turns();
            let released = std::mem::take(&mut self.released);
            let mut hungry = std::mem::take(&mut self.hungry);
            if !released.is_empty() {
                let helpers = self.peers.iter().filter(|(_, peer)| {
                    peer.has_room() && released.iter().any(|piece| peer.pieces.get(*piece))
                });
                hungry.extend(helpers.map(|(&id, _)| id));
            }
            self.best_first(hungry).into_iter().for_each(|id| self.ask(id));
            if self.leaving.is_empty() {
                return;
            }
        }
    }

    /// Those who deliver come before those who might, and silent ones come last.
    fn best_first(&self, ids: impl IntoIterator<Item = PeerId>) -> Vec<PeerId> {
        let rank = |id: PeerId| {
            let chance = u32::from_ne_bytes(random::bytes());
            Some(((self.peers.get(&id)?.rank(), chance), id))
        };
        let mut ranking: Vec<_> = ids.into_iter().filter_map(rank).collect();
        ranking.sort_unstable();
        ranking.into_iter().map(|(_, id)| id).collect()
    }

    /// Pieces that were wrong go on to somebody else when a turn is over.
    fn pass_turns(&mut self) {
        if self.picker.suspicious().is_empty() {
            return;
        }
        let now = Instant::now();
        let is_limited = self.is_limited();
        let is_willing = |(id, peer): &(&PeerId, &Peer)| {
            !peer.is_choking
                && peer.is_interesting
                && (!is_limited || peer.is_source())
                && !self.picker.owes_a_piece(**id)
        };
        let willing = self.peers.iter().filter(is_willing);
        let mut volunteers: Vec<Volunteer> =
            willing.map(|(&id, peer)| Volunteer { id, rank: peer.rank(), since: peer.since }).collect();
        for piece in self.picker.suspicious().iter().copied().collect::<Vec<_>>() {
            if volunteers.is_empty() {
                return;
            }
            let has_it = |volunteer: &&Volunteer| {
                self.peers.get(&volunteer.id).is_some_and(|peer| peer.pieces.get(piece))
            };
            let those = volunteers.iter().filter(has_it);
            let Some(Passed { from, to, has_data }) = self.picker.pass_on(piece, those, now) else {
                continue;
            };
            if has_data {
                self.disk.send(Job::Drop(piece));
            }
            if let Some(from) = from {
                self.give_up(from, |block| block.piece == piece);
            }
            volunteers.retain(|volunteer| volunteer.id != to);
            self.hungry.insert(to);
        }
    }

    fn introduce(&self, other: &Handshake, output: &mut Vec<u8>) {
        match self.have.count() {
            _ if other.is_fast && self.have.is_full() => Message::HaveAll.encode(output),
            0 if other.is_fast => Message::HaveNone.encode(output),
            0 => {}
            _ => Message::Bitfield(self.have.as_bytes().to_vec()).encode(output),
        }
        if other.has_extensions {
            let introduction = Introduction {
                client: CLIENT.to_owned(),
                metadata: if self.meta.is_private { 0 } else { METADATA },
                pex: if self.meta.is_private { 0 } else { PEX },
                metadata_size: (!self.meta.is_private).then_some(self.meta.info.len()),
                port: Some(*self.network.port.borrow()).filter(|port| *port != 0),
                requests: Some(MAX_REQUESTS),
            };
            Message::Extended(0, introduction.encode()).encode(output);
        }
        if other.has_dht && !self.meta.is_private {
            let port = self.network.dht_port();
            port.into_iter().for_each(|port| Message::Port(port).encode(output));
        }
    }

    fn hear(&mut self, id: PeerId, event: Event) {
        let pieces = self.meta.pieces();
        let Some(peer) = self.peers.get_mut(&id) else { return };
        peer.fuss += fuss(&event);
        if peer.fuss > MAX_FUSS {
            return self.leaving.push(id);
        }
        match event {
            Event::Gone => self.leaving.push(id),
            Event::Data { block, data, permit } => self.take(id, block, data, permit),
            Event::Introduced(introduction) => {
                if let Some(port) = introduction.port {
                    let door = SocketAddr::new(peer.link.address.ip(), port);
                    peer.door.get_or_insert(door);
                }
                if let Some(requests) = introduction.requests {
                    peer.limit = (requests as f64).min(MAX_WINDOW);
                }
            }
            Event::Found(peers) => {
                let now = Instant::now();
                if peer.last_pex.is_none_or(|last| now - last > PEX_INTERVAL / 2) {
                    peer.last_pex = Some(now);
                    let teller = peer.link.address.ip();
                    let credible = peers.into_iter().filter(|peer| is_credible(*peer, teller));
                    let credible = credible.take(MAX_PEX * 2).collect();
                    self.learn(credible);
                }
            }
            Event::Message(message) => match message {
                Message::Choke => {
                    peer.is_choking = true;
                    // With the newer protocol, every request gets an answer of its own.
                    if !peer.link.is_fast {
                        self.release_all(id);
                    }
                }
                Message::Unchoke => {
                    peer.is_choking = false;
                    peer.last_data = Instant::now();
                    self.hungry.insert(id);
                }
                Message::Interested => {
                    self.has_newcomer |= !peer.is_interested;
                    peer.is_interested = true;
                }
                Message::NotInterested => peer.is_interested = false,
                Message::Have(piece) if piece < pieces => {
                    if peer.pieces.set(piece) {
                        self.picker.peer_has(piece);
                        peer.link.pieces.store(peer.pieces.count(), Ordering::Relaxed);
                        if self.wanted.get(piece) {
                            peer.is_dry &= !self.picker.is_fresh(piece);
                            self.hungry.insert(id);
                        }
                        // Only then does it change anything. A look at all pieces would be expensive.
                        if peer.pieces.is_full() || (!peer.is_interesting && self.wanted.get(piece)) {
                            self.weigh(id);
                        }
                    }
                }
                Message::Bitfield(bytes) => match Bitfield::from_bytes(&bytes, pieces) {
                    Some(bits) => self.replace_pieces(id, bits),
                    None => self.leaving.push(id),
                },
                Message::HaveAll if peer.link.is_fast => self.replace_pieces(id, Bitfield::full(pieces)),
                Message::HaveNone if peer.link.is_fast => self.replace_pieces(id, Bitfield::new(pieces)),
                Message::Reject(request) if peer.link.is_fast => {
                    let block = request.block();
                    if peer.asked.remove(&block) {
                        peer.link.owed.fetch_sub(1, Ordering::Relaxed);
                        self.picker.release(block, id);
                        self.released.insert(block.piece);
                        // Asking the same one again at once would go round in circles.
                        peer.window = (peer.window / 2.0).max(1.0);
                        peer.rests_until.get_or_insert_with(Instant::now);
                    }
                }
                Message::Port(port) => {
                    let address = SocketAddr::new(peer.link.address.ip(), port);
                    if !self.meta.is_private {
                        self.network.meet_node(address);
                    }
                }
                _ => self.leaving.push(id),
            },
        }
    }

    fn replace_pieces(&mut self, id: PeerId, pieces: Bitfield) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        self.picker.forget_pieces(&peer.pieces);
        pieces.ones().for_each(|piece| self.picker.peer_has(piece));
        (peer.pieces, peer.is_dry) = (pieces, false);
        self.weigh(id);
    }

    /// Decides whether they have something for us, or are of no use at all.
    fn weigh(&mut self, id: PeerId) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        peer.link.pieces.store(peer.pieces.count(), Ordering::Relaxed);
        if peer.pieces.is_full() {
            if let Some(known) = self.known.get_mut(&peer.link.address) {
                known.is_seed = true;
            }
            // Neither side has anything to offer to the other.
            if self.is_complete {
                return self.leaving.push(id);
            }
        }
        let is_interesting = !self.is_complete && peer.pieces.has_any_of(&self.wanted);
        if is_interesting != peer.is_interesting {
            peer.is_interesting = is_interesting;
            let message = if is_interesting { Message::Interested } else { Message::NotInterested };
            if !peer.link.send(&[message]) {
                return self.leaving.push(id);
            }
        }
        self.hungry.insert(id);
    }

    /// Whether nobody else may be asked for the time being.
    fn is_limited(&self) -> bool {
        let most = self.running.max_sources.load(Ordering::Relaxed) as usize;
        most < MAX_PEERS && self.peers.values().filter(|peer| peer.is_source()).count() >= most
    }

    fn ask(&mut self, id: PeerId) {
        let is_limited = self.is_limited();
        let Some(peer) = self.peers.get_mut(&id) else { return };
        if !peer.has_room() || (is_limited && !peer.is_source()) {
            return;
        }
        let (room, now) = (peer.room(), Instant::now());
        let candidate = Candidate { id, pieces: &peer.pieces, is_dry: peer.is_dry };
        let asked = &peer.asked;
        let (blocks, is_dry) =
            self.picker.pick(&self.meta, candidate, |block| asked.contains(&block), room, now);
        peer.is_dry = is_dry;
        if blocks.is_empty() {
            return;
        }
        if peer.asked.is_empty() {
            peer.last_data = now;
        }
        peer.asked.extend(&blocks);
        peer.link.owed.fetch_add(blocks.len() as i64, Ordering::Relaxed);
        let requests: Vec<Message> =
            blocks.into_iter().map(|block| Message::Request(request(&self.meta, block))).collect();
        if !peer.link.send(&requests) {
            self.leaving.push(id);
        }
    }

    fn take(&mut self, id: PeerId, block: Block, data: Vec<u8>, permit: OwnedSemaphorePermit) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        let now = Instant::now();
        peer.last_data = now;
        peer.useful_since = now;
        peer.is_snubbed = false;
        peer.rests_until = None;
        if peer.asked.remove(&block) && peer.is_accelerating {
            peer.window = (peer.window + 1.0).min(peer.limit);
        }
        // One that was given up may still arrive, and is as good as any other.
        if self.picker.arrived(block, id, now) {
            if self.picker.suspicious().contains(&block.piece) {
                self.note(block.piece, [(block.index, id, digest(&data))].into());
            }
            self.disk.send(Job::Write { block, data, permit });
            if self.picker.is_ending() {
                self.cancel_elsewhere(id, block);
            }
        }
        self.hungry.insert(id);
    }

    fn cancel_elsewhere(&mut self, id: PeerId, block: Block) {
        let cancel = Message::Cancel(request(&self.meta, block));
        for (&other, peer) in self.peers.iter_mut().filter(|(other, _)| **other != id) {
            if peer.asked.remove(&block) {
                self.hungry.insert(other);
                if !peer.link.send(std::slice::from_ref(&cancel)) {
                    self.leaving.push(other);
                }
            }
        }
    }

    /// Keeps what is needed to find out who lies.
    fn note(&mut self, piece: u32, claims: BTreeSet<(u32, PeerId, u64)>) {
        let count = self.cases.values().map(|case| case.claims.len()).sum::<usize>();
        if count + claims.len() > MAX_EVIDENCE {
            return;
        }
        let addresses: Vec<_> =
            claims.iter().filter_map(|&(_, id, _)| Some((id, self.address_of(id)?))).collect();
        let case = self.cases.entry(piece).or_default();
        case.addresses.extend(addresses);
        case.claims.extend(claims);
    }

    /// `digests` tells the blocks of a wrong piece from those that are right later.
    fn judge(&mut self, piece: u32, is_good: bool, digests: Vec<u64>) {
        if is_good {
            for id in self.picker.finished(piece) {
                if let Some(peer) = self.peers.get_mut(&id) {
                    peer.is_proven = true;
                }
            }
            if let Some(case) = self.cases.remove(&piece) {
                let is_wrong = |claim: &&(u32, PeerId, u64)| {
                    digests.get(claim.0 as usize).is_some_and(|right| *right != claim.2)
                };
                let liars: BTreeSet<PeerId> =
                    case.claims.iter().filter(is_wrong).map(|claim| claim.1).collect();
                for id in liars {
                    if let Some(&address) = case.addresses.get(&id) {
                        self.ban(id, address);
                    }
                }
            }
            self.have.set(piece);
            self.wanted.clear(piece);
            self.news.push(piece);
            return;
        }
        let senders = self.picker.was_wrong(piece, Instant::now());
        // Otherwise it may have been any of them.
        if let Some(&only) = senders.first()
            && senders.iter().all(|sender| *sender == only)
        {
            let noted = || self.cases.get(&piece)?.addresses.get(&only).copied();
            if let Some(address) = self.address_of(only).or_else(noted) {
                self.ban(only, address);
            }
            return;
        }
        let claims = (0..).zip(senders).zip(digests).map(|((block, id), digest)| (block, id, digest));
        self.note(piece, claims.filter(|(_, id, _)| *id != UNKNOWN).collect());
    }

    fn address_of(&self, id: PeerId) -> Option<Address> {
        let peer = self.peers.get(&id)?;
        Some(Address { ip: peer.link.address.ip(), door: peer.door })
    }

    fn ban(&mut self, id: PeerId, address: Address) {
        let is_new = !self.banned.contains_key(&address.ip);
        if !is_new || self.banned.len() < MAX_BANNED {
            let doors = self.banned.entry(address.ip).or_default();
            let door = address.door.map_or(0, |door| door.port());
            if doors.len() < MAX_LIARS && !doors.contains(&door) {
                doors.push(door);
            }
        }
        if let Some(door) = address.door {
            self.known.remove(&door);
        }
        self.leaving.push(id);
    }

    fn spread_news(&mut self) {
        let news = std::mem::take(&mut self.news);
        for (&id, peer) in &self.peers {
            let unknown: Vec<Message> = news
                .iter()
                .filter(|piece| !peer.pieces.get(**piece))
                .map(|&piece| Message::Have(piece))
                .collect();
            if !unknown.is_empty() && !peer.link.send(&unknown) {
                self.leaving.push(id);
            }
        }
        self.weigh_all();
    }

    fn weigh_all(&mut self) {
        let ids: Vec<PeerId> = self.peers.keys().copied().collect();
        ids.into_iter().for_each(|id| self.weigh(id));
    }

    /// The selection has changed, or somebody has changed a finished file.
    fn start_over(&mut self) {
        for (&id, peer) in &mut self.peers {
            peer.is_dry = false;
            let cancels: Vec<Message> =
                peer.asked.drain().map(|block| Message::Cancel(request(&self.meta, block))).collect();
            if !cancels.is_empty() && !peer.link.send(&cancels) {
                self.leaving.push(id);
            }
        }
        self.have = self.storage.have();
        self.wanted = self.storage.wanted();
        self.picker.want(&self.meta, &self.wanted, &self.storage.partial());
        // More of them may still wait for the disk.
        self.picker.suspicious().iter().for_each(|&piece| self.disk.send(Job::Drop(piece)));
        if self.is_complete && !self.storage.is_complete() {
            self.is_complete = false;
            self.network.set_loading(self.meta.info_hash, true);
            let now = Instant::now();
            self.lonely_since = now;
            // They were let go because there was nothing left to ask for.
            self.known
                .values_mut()
                .filter(|known| known.failures == 0)
                .for_each(|known| known.next_try = now);
            self.enter(if self.peers.is_empty() {
                TorrentPhase::Connecting
            } else {
                TorrentPhase::Downloading
            });
            self.call_more();
        }
        self.weigh_all();
        self.look_for_completion();
    }

    fn look_for_completion(&mut self) {
        if self.is_complete || !self.storage.is_complete() {
            return;
        }
        self.is_complete = true;
        self.network.set_loading(self.meta.info_hash, false);
        self.settle();
        self.discovery.completed();
        self.spread_news();
        self.enter(TorrentPhase::Complete);
    }

    /// Somebody else may take over what they were asked for.
    fn release_all(&mut self, id: PeerId) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        for block in peer.asked.drain() {
            self.picker.release(block, id);
            self.released.insert(block.piece);
        }
    }

    fn part(&mut self, id: PeerId) {
        self.release_all(id);
        let Some(peer) = self.peers.remove(&id) else { return };
        if let Some(conversation) = &peer.conversation {
            conversation.abort();
        }
        self.picker.peer_gone(id, &peer.pieces);
        self.running.links.lock().unwrap().remove(&id);
        if self.peers.is_empty() {
            self.lonely_since = Instant::now();
        }
        if !peer.link.is_incoming {
            let was_useful =
                [&peer.link.received, &peer.link.sent].iter().any(|bytes| bytes.load(Ordering::Relaxed) > 0);
            self.set_free(peer.link.address, !was_useful);
        }
    }

    /// They keep a block or a whole piece from others without sending it.
    fn give_up(&mut self, id: PeerId, is_meant: impl Fn(&Block) -> bool) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        let blocks: Vec<Block> = peer.asked.iter().copied().filter(is_meant).collect();
        let mut cancels = Vec::new();
        for block in blocks {
            peer.asked.remove(&block);
            self.picker.release(block, id);
            self.released.insert(block.piece);
            cancels.push(Message::Cancel(request(&self.meta, block)));
        }
        if !cancels.is_empty() && !peer.link.send(&cancels) {
            self.leaving.push(id);
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let mut sources = 0;
        let (mut stuck, mut useless) = (Vec::new(), Vec::new());
        let (is_full, is_full_of_callers) = (!self.has_place(false), !self.has_place(true));
        for (&id, peer) in &mut self.peers {
            peer.measure();
            if peer.speed > 1.0 {
                sources += 1;
            }
            if peer.link.is_waiting.load(Ordering::Relaxed) {
                peer.last_data = now;
                self.picker.excuse(id, TICK);
            }
            if peer.rests_until.is_some_and(|end| now >= end) {
                peer.rests_until = None;
            }
            if !peer.asked.is_empty() && now - peer.last_data > SNUBBED {
                (peer.is_snubbed, peer.is_accelerating, peer.window) = (true, false, 1.0);
                peer.rests_until = Some(now + REST);
                stuck.push(id);
            }
            if peer.is_served() {
                peer.useful_since = now;
            }
            let is_in_the_way = is_full || (is_full_of_callers && peer.link.is_incoming);
            if is_in_the_way && now - peer.useful_since > USELESS {
                useless.push(id);
            }
            peer.fuss = peer.fuss.saturating_sub(CALM);
        }
        stuck.into_iter().for_each(|id| self.give_up(id, |_| true));
        // Makes room for others who may be better.
        self.leaving.extend(useless.into_iter().take(MAX_REPLACED));
        // Another torrent has begun to load something.
        let places = self.network.places(!self.is_complete);
        let surplus = self.peers.len().saturating_sub(places);
        if surplus > 0 {
            self.leaving.extend(self.least_useful().into_iter().take(surplus).map(|(id, _)| id));
        }
        let ids: Vec<PeerId> = self.peers.keys().copied().collect();
        self.hungry.extend(&ids);
        ids.into_iter().for_each(|id| self.gossip(id));
        self.call_more();

        self.running.sources.store(sources, Ordering::Relaxed);
        *self.running.problem.lock().unwrap() = self.discovery.problem();
        self.settle();
        if self.phase == TorrentPhase::Downloading
            && self.peers.is_empty()
            && now - self.lonely_since > Duration::from_secs(5)
        {
            self.enter(TorrentPhase::Connecting);
        }
    }

    /// Those with a connection first, then others who have never failed.
    fn best_peers(&self) -> Vec<SocketAddr> {
        let mut peers: Vec<SocketAddr> = self.peers.values().filter_map(|peer| peer.door).collect();
        let good =
            self.known.iter().filter(|(address, known)| known.failures == 0 && !peers.contains(address));
        let good: Vec<SocketAddr> = good.map(|(address, _)| *address).collect();
        peers.extend(good);
        peers.truncate(MAX_REMEMBERED);
        peers
    }

    /// Brings the numbers for the trackers up to date.
    fn settle(&self) {
        let (stored, total) = self.storage.progress();
        self.account.left.store(total.saturating_sub(stored), Ordering::Relaxed);
        self.account.downloaded.store(self.traffic.received(), Ordering::Relaxed);
        self.account.uploaded.store(self.uploaded_before + self.traffic.sent(), Ordering::Relaxed);
    }

    /// Tells somebody about the others once a minute.
    fn gossip(&mut self, id: PeerId) {
        if self.meta.is_private {
            return;
        }
        let Some(peer) = self.peers.get(&id) else { return };
        let pex_id = peer.link.pex_id.load(Ordering::Relaxed);
        if pex_id == 0 || self.round.wrapping_sub(peer.last_gossip) < PEX_ROUNDS {
            return;
        }
        let doors: HashSet<SocketAddr> = self
            .peers
            .iter()
            .filter(|(other, _)| **other != id)
            .filter_map(|(_, other)| other.door)
            .filter(|door| is_credible(*door, peer.link.address.ip()))
            .collect();
        let added: Vec<SocketAddr> = doors.difference(&peer.told).copied().take(MAX_PEX).collect();
        let dropped: Vec<SocketAddr> = peer.told.difference(&doors).copied().take(MAX_PEX).collect();
        let round = self.round;
        let Some(peer) = self.peers.get_mut(&id) else { return };
        peer.last_gossip = round;
        if added.is_empty() && dropped.is_empty() {
            return;
        }
        peer.told.extend(&added);
        dropped.iter().for_each(|door| {
            peer.told.remove(door);
        });
        let message = Message::Extended(pex_id, pex_message(&added, &dropped));
        if !peer.link.send(&[message]) {
            self.leaving.push(id);
        }
    }

    /// Those who give the most get the most, plus one by chance. When complete, it is about who takes
    /// it the fastest.
    fn choose_whom_to_serve(&mut self, is_regular: bool) {
        if is_regular {
            self.round = self.round.wrapping_add(1);
        } else if self.peers.values().filter(|peer| peer.is_served()).count() >= UPLOAD_SLOTS {
            return;
        }
        let mut ranking: Vec<(PeerId, f64)> = self
            .peers
            .iter()
            .filter(|(_, peer)| peer.is_interested && (self.is_complete || !peer.is_snubbed))
            .map(|(&id, peer)| (id, if self.is_complete { peer.upload_speed } else { peer.speed }))
            .collect();
        ranking.sort_by(|(_, a), (_, b)| b.total_cmp(a));
        let mut chosen: HashSet<PeerId> = ranking.iter().take(UPLOAD_SLOTS - 1).map(|(id, _)| *id).collect();
        let rest: Vec<PeerId> = self
            .peers
            .iter()
            .filter(|(id, peer)| peer.is_interested && !chosen.contains(id))
            .map(|(id, _)| *id)
            .collect();
        let is_still_there = self.lucky.is_some_and(|lucky| rest.contains(&lucky));
        if !is_still_there || (is_regular && self.round.is_multiple_of(LUCKY_ROUNDS)) {
            self.lucky = rest.get(random::below(rest.len())).copied();
        }
        chosen.extend(self.lucky);
        for (&id, peer) in &self.peers {
            let hears = match (!peer.link.is_choked.load(Ordering::Relaxed), chosen.contains(&id)) {
                (false, true) => peer.link.unchoke(),
                // Nobody loses the place just because somebody else came between two rounds.
                (true, false) if is_regular => peer.link.choke(),
                _ => true,
            };
            if !hears {
                self.leaving.push(id);
            }
        }
    }
}

/// What a message costs us, if others may repeat it and it is of no use to them to do so.
fn fuss(event: &Event) -> u32 {
    match event {
        // Everything is counted again.
        Event::Message(Message::Bitfield(_) | Message::HaveAll | Message::HaveNone) => 20,
        // Leads to a packet for the DHT and an entry there.
        Event::Message(Message::Port(_)) => 20,
        Event::Introduced(_) => 5,
        Event::Message(Message::Choke | Message::Unchoke) => 1,
        _ => 0,
    }
}

impl Peer {
    fn rank(&self) -> Rank {
        let merit = match self.link.received.load(Ordering::Relaxed) {
            _ if self.is_proven => 0,
            1.. => 1,
            0 => 2,
        };
        (self.is_snubbed, merit, Reverse(self.speed as u64))
    }

    fn home(&self) -> IpAddr {
        household(self.link.address.ip())
    }

    /// Whether one side has something that the other wants.
    fn wants_something(&self) -> bool {
        self.is_interested || self.is_interesting
    }

    fn is_served(&self) -> bool {
        self.is_interested && !self.link.is_choked.load(Ordering::Relaxed)
    }

    /// Whether they may lose their place to somebody else.
    fn is_dispensable(&self, now: Instant) -> bool {
        let patience = if self.wants_something() { USELESS } else { IDLE };
        now.saturating_duration_since(self.useful_since) > patience
    }

    /// Whether they are sending something.
    fn is_source(&self) -> bool {
        !self.asked.is_empty() && !self.is_snubbed
    }

    /// Whether to ask them for more. In bundles, which saves packets.
    fn has_room(&self) -> bool {
        let room = self.room();
        !self.is_choking
            && self.is_interesting
            && self.rests_until.is_none()
            && room > 0
            && (self.asked.is_empty() || room >= self.most_asked() / 4)
    }

    fn room(&self) -> usize {
        self.most_asked().saturating_sub(self.asked.len())
    }

    fn most_asked(&self) -> usize {
        self.window.min(self.limit) as usize
    }

    /// Once a second.
    fn measure(&mut self) {
        let (received, sent) =
            (self.link.received.load(Ordering::Relaxed), self.link.sent.load(Ordering::Relaxed));
        let smooth =
            |speed: f64, new: u64| if speed == 0.0 { new as f64 } else { speed * 0.7 + new as f64 * 0.3 };
        self.speed = smooth(self.speed, received - self.received);
        self.upload_speed = smooth(self.upload_speed, sent - self.sent);
        (self.received, self.sent) = (received, sent);
        let shown = |speed: f64| if speed < 1.0 { 0 } else { speed as u64 };
        self.link.speed.store(shown(self.speed), Ordering::Relaxed);
        self.link.upload_speed.store(shown(self.upload_speed), Ordering::Relaxed);
        let needed = self.speed * PIPELINE / f64::from(BLOCK);
        if self.is_accelerating && self.window > needed * 2.0 + FIRST_WINDOW * 4.0 {
            self.is_accelerating = false;
        }
        if !self.is_accelerating && !self.is_snubbed {
            self.window = (needed + 2.0).min(self.limit);
        }
    }
}

fn request(meta: &Metainfo, block: Block) -> Request {
    Request { piece: block.piece, offset: block.offset(), length: meta.block_size(block.piece, block.index) }
}

#[cfg(any(test, feature = "fuzzing"))]
pub mod stage;
