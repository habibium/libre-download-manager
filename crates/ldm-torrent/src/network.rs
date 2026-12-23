//! What all torrents share: our name, the port for incoming connections, the DHT. Exists only while
//! at least one of them needs it.

use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use std::{fs, io};

use ldm_engine::{TorrentNetwork, TorrentSettings, files};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{OnceCell, OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::{AbortHandle, JoinSet};
use tokio::time::timeout;

use crate::address::canonical;
use crate::dht::Dht;
use crate::lsd::{self, LocalPeers};
use crate::metainfo::{Hash, InfoHash};
use crate::wire::{HANDSHAKE, Handshake, compact, compact_v4, compact_v6};
use crate::{Options, tracker, upnp};

const IS_PHONE: bool = cfg!(any(target_os = "android", target_os = "ios"));
/// Of all torrents together.
const MAX_CONNECTIONS: usize = if IS_PHONE { 80 } else { 250 };
/// Of one torrent.
pub const MAX_PEERS: usize = if IS_PHONE { 40 } else { 80 };
/// What torrents that only send keep while others are loading, unless there are too many of them.
const FEW_PEERS: usize = 10;
/// Blocks of 16 KiB that wait to be written.
const MAX_BUFFERED: usize = 512;
/// Callers that have not said yet what they want, for each kind of address. The oldest gives way.
const MAX_STRANGERS: usize = 32;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const PORT_ATTEMPTS: usize = 10;
const CACHE_INTERVAL: Duration = Duration::from_secs(10 * 60);

/// Somebody who has called us.
pub struct Caller {
    pub stream: TcpStream,
    pub address: SocketAddr,
    pub handshake: Handshake,
    pub permit: OwnedSemaphorePermit,
}

type Torrents = Arc<Mutex<HashMap<InfoHash, Entry>>>;

/// A torrent that runs, until nobody receives its callers any more.
struct Entry {
    callers: mpsc::Sender<Caller>,
    is_loading: bool,
}

pub struct Network {
    pub peer_id: Hash,
    pub environment: TorrentNetwork,
    pub buffered: Arc<Semaphore>,
    pub connections: Arc<Semaphore>,
    /// 0 while nobody can call us.
    pub port: watch::Receiver<u16>,
    options: Arc<Options>,
    torrents: Torrents,
    dht: OnceCell<Vec<Arc<Dht>>>,
    local: OnceCell<Option<Arc<LocalPeers>>>,
    tasks: Mutex<Vec<AbortHandle>>,
}

impl Network {
    pub fn start(options: Arc<Options>, environment: TorrentNetwork) -> Arc<Self> {
        let (port_sender, port) = watch::channel(0);
        let network = Arc::new(Self {
            peer_id: tracker::peer_id(),
            buffered: Arc::new(Semaphore::new(MAX_BUFFERED)),
            connections: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            port,
            options,
            torrents: Arc::default(),
            dht: OnceCell::new(),
            local: OnceCell::new(),
            tasks: Mutex::default(),
            environment: environment.clone(),
        });
        let door = Door {
            network: Arc::downgrade(&network),
            torrents: network.torrents.clone(),
            connections: network.connections.clone(),
        };
        network.keep(tokio::spawn(door.keep_open(environment, port_sender)).abort_handle());
        network
    }

    fn keep(&self, task: AbortHandle) {
        self.tasks.lock().unwrap().push(task);
    }

    /// Callers who ask for this torrent get to it until the receiver is dropped.
    pub fn answer(&self, hash: InfoHash, is_loading: bool) -> mpsc::Receiver<Caller> {
        let (callers, receiver) = mpsc::channel(8);
        let mut torrents = self.torrents.lock().unwrap();
        torrents.retain(|_, entry| !entry.callers.is_closed());
        torrents.insert(hash, Entry { callers, is_loading });
        receiver
    }

    pub fn set_loading(&self, hash: InfoHash, is_loading: bool) {
        if let Some(entry) = self.torrents.lock().unwrap().get_mut(&hash) {
            entry.is_loading = is_loading;
        }
    }

    /// How many connections each torrent may have at the moment.
    pub fn places(&self, is_loading: bool) -> usize {
        let torrents = self.torrents.lock().unwrap();
        let running = torrents.values().filter(|entry| !entry.callers.is_closed());
        let (loading, sending): (Vec<_>, Vec<_>) = running.partition(|entry| entry.is_loading);
        let (for_loading, for_sending) = shares(loading.len(), sending.len());
        if is_loading { for_loading } else { for_sending }
    }

    /// Waits a moment for the port to be known, because others are told about it.
    pub async fn wait_for_port(&self) -> u16 {
        let mut port = self.port.clone();
        let known = timeout(Duration::from_secs(2), port.wait_for(|port| *port != 0)).await;
        known.ok().and_then(Result::ok).map_or(0, |port| *port)
    }

    /// Starts with the first torrent that may use it. Private ones may not.
    pub async fn dht(self: &Arc<Self>) -> &[Arc<Dht>] {
        self.dht
            .get_or_init(|| async {
                if self.options.bootstrap.is_empty() {
                    return Vec::new();
                }
                let port = self.wait_for_port().await;
                let cache = self.environment.cache.join("dht.nodes");
                let known = load_nodes(&cache);
                let mut instances = Vec::new();
                for is_v4 in [true, false] {
                    if let Some(socket) = dht_socket(is_v4, port).await {
                        instances.push(Arc::new(Dht::start(
                            socket,
                            self.options.bootstrap.clone(),
                            known.clone(),
                        )));
                    }
                }
                let remembered = remember_nodes(instances.iter().map(Arc::downgrade).collect(), cache);
                self.keep(tokio::spawn(remembered).abort_handle());
                instances
            })
            .await
    }

    pub fn dht_port(&self) -> Option<u16> {
        self.dht.get()?.first().map(|dht| dht.port)
    }

    /// A node that another user runs.
    pub fn meet_node(&self, address: SocketAddr) {
        self.dht.get().into_iter().flatten().for_each(|dht| dht.meet(address));
    }

    pub async fn local_peers(&self) -> Option<&Arc<LocalPeers>> {
        let start = || async {
            let is_useful = self.options.local_discovery && lsd::has_neighbours();
            let local = Arc::new(is_useful.then(LocalPeers::new)?.ok()?);
            let listener = local.clone();
            self.keep(tokio::spawn(async move { listener.listen().await }).abort_handle());
            Some(local)
        };
        self.local.get_or_init(start).await.as_ref()
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        self.tasks.lock().unwrap().iter().for_each(AbortHandle::abort);
    }
}

#[derive(Clone)]
struct Door {
    network: Weak<Network>,
    torrents: Torrents,
    connections: Arc<Semaphore>,
}

impl Door {
    /// Follows the settings: another port or the wish to ask the router take effect at once.
    async fn keep_open(self, environment: TorrentNetwork, port: watch::Sender<u16>) {
        let mut settings = environment.settings.clone();
        loop {
            let TorrentSettings { port: wanted, upnp } = *settings.borrow_and_update();
            let listeners = listen(wanted).or_else(|error| {
                if wanted == 0 {
                    return Err(error);
                }
                eprintln!("port {wanted} for torrents is not available, using another one: {error}");
                listen(0)
            });
            let mut tasks = JoinSet::new();
            if let Ok((bound, listeners)) = listeners {
                port.send_replace(bound);
                for listener in listeners {
                    tasks.spawn(self.clone().accept(listener));
                }
                if upnp {
                    tasks.spawn(upnp::keep_open(environment.transport.clone(), bound));
                }
            }
            let has_changed = async {
                loop {
                    if settings.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                    let now = *settings.borrow_and_update();
                    if now != (TorrentSettings { port: wanted, upnp }) {
                        return;
                    }
                }
            };
            has_changed.await;
            port.send_replace(0);
            tasks.shutdown().await;
            // The new values are read again above.
            settings.mark_changed();
        }
    }

    async fn accept(self, listener: TcpListener) {
        let mut strangers: VecDeque<AbortHandle> = VecDeque::new();
        loop {
            match listener.accept().await {
                Ok((stream, address)) => {
                    strangers.retain(|stranger| !stranger.is_finished());
                    if strangers.len() >= MAX_STRANGERS
                        && let Some(oldest) = strangers.pop_front()
                    {
                        oldest.abort();
                    }
                    let door = self.clone();
                    let stranger = async move { door.receive(stream, canonical(address)).await };
                    strangers.push_back(tokio::spawn(stranger).abort_handle());
                }
                // Out of files, most likely.
                Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
            }
        }
    }

    async fn receive(&self, mut stream: TcpStream, address: SocketAddr) -> Option<()> {
        let mut bytes = [0; HANDSHAKE];
        timeout(HANDSHAKE_TIMEOUT, stream.read_exact(&mut bytes)).await.ok()?.ok()?;
        let handshake = Handshake::decode(&bytes)?;
        if self.network.upgrade()?.peer_id == handshake.peer_id {
            return None;
        }
        let torrent = self.torrents.lock().unwrap().get(&handshake.info_hash)?.callers.clone();
        let permit = self.connections.clone().try_acquire_owned().ok()?;
        torrent.send(Caller { stream, address, handshake, permit }).await.ok()
    }
}

/// Of the connections for all torrents, for each that is loading and each that only sends.
fn shares(loading: usize, sending: usize) -> (usize, usize) {
    let few = FEW_PEERS.min(MAX_CONNECTIONS / (loading + sending).max(1));
    let for_loading = MAX_PEERS.min((MAX_CONNECTIONS - few * sending) / loading.max(1));
    let for_sending = MAX_PEERS.min((MAX_CONNECTIONS - for_loading * loading) / sending.max(1));
    (for_loading, for_sending)
}

/// The same port for both kinds of addresses.
fn listen(port: u16) -> io::Result<(u16, Vec<TcpListener>)> {
    let mut last = io::Error::from(io::ErrorKind::AddrInUse);
    for _ in 0..PORT_ATTEMPTS {
        let v4 = match tcp_socket((Ipv4Addr::UNSPECIFIED, port).into()) {
            Ok(v4) => v4,
            Err(error) => {
                last = error;
                // Trying again only helps if the system picks another port.
                if port == 0 { continue } else { break }
            }
        };
        let bound = v4.local_addr()?.port();
        match tcp_socket((Ipv6Addr::UNSPECIFIED, bound).into()) {
            Ok(v6) => return Ok((bound, vec![v4, v6])),
            Err(error) if error.kind() == io::ErrorKind::AddrInUse && port == 0 => last = error,
            // This system does without IPv6.
            Err(_) => return Ok((bound, vec![v4])),
        }
    }
    Err(last)
}

fn tcp_socket(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, Some(Protocol::TCP))?;
    if address.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    // On Windows this would let other programs take the port away.
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    socket.listen(64)?;
    TcpListener::from_std(socket.into())
}

/// The same number as for TCP if possible, as routers let through what the user has opened.
async fn dht_socket(is_v4: bool, port: u16) -> Option<UdpSocket> {
    let address = |port: u16| -> SocketAddr {
        if is_v4 { (Ipv4Addr::UNSPECIFIED, port).into() } else { (Ipv6Addr::UNSPECIFIED, port).into() }
    };
    if !is_v4 && !has_ipv6() {
        return None;
    }
    let bind = |port: u16| {
        let socket = Socket::new(Domain::for_address(address(port)), Type::DGRAM, Some(Protocol::UDP))?;
        if !is_v4 {
            socket.set_only_v6(true)?;
        }
        socket.set_nonblocking(true)?;
        socket.bind(&address(port).into())?;
        UdpSocket::from_std(socket.into())
    };
    bind(port).or_else(|_| bind(0)).ok()
}

/// Whether there is a way to the internet. Choosing the route sends nothing.
fn has_ipv6() -> bool {
    let outside: SocketAddr = ([0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888], 53).into();
    std::net::UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).is_ok_and(|socket| socket.connect(outside).is_ok())
}

fn load_nodes(path: &Path) -> Vec<SocketAddr> {
    let Ok(bytes) = fs::read(path) else { return Vec::new() };
    let Some(nodes) = crate::bencode::parse(&bytes) else { return Vec::new() };
    let mut known = compact_v4(nodes.bytes("nodes").unwrap_or_default());
    known.extend(compact_v6(nodes.bytes("nodes6").unwrap_or_default()));
    known
}

/// Makes the next start quicker, and spares the few servers that help newcomers.
async fn remember_nodes(instances: Vec<Weak<Dht>>, path: PathBuf) {
    let mut pause = Duration::from_secs(60);
    loop {
        tokio::time::sleep(pause).await;
        pause = CACHE_INTERVAL;
        let mut nodes = Vec::new();
        for instance in &instances {
            let Some(instance) = instance.upgrade() else { return };
            nodes.extend(instance.nodes().await);
        }
        if nodes.is_empty() {
            continue;
        }
        let (v4, v6): (Vec<SocketAddr>, Vec<SocketAddr>) = nodes.into_iter().partition(SocketAddr::is_ipv4);
        let (v4, v6) = (compact(&v4), compact(&v6));
        let content =
            crate::bencode::Dictionary::default().with("nodes", &v4[..]).with("nodes6", &v6[..]).encode();
        let path = path.clone();
        let _ = tokio::task::spawn_blocking(move || files::write_private(&path, &content)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn whoever_loads_gets_the_most_places() {
        assert_eq!([1, 4, 200].map(|sending| shares(0, sending).1), [80, 62, 1]);
        assert_eq!([1, 3, 5, 300].map(|loading| shares(loading, 0).0), [80, 80, 50, 0]);
        assert_eq!([shares(1, 4), shares(1, 20), shares(1, 200)], [(80, 42), (50, 10), (50, 1)]);
        assert_eq!([shares(4, 1), shares(10, 10)], [(60, 10), (15, 10)]);
    }

    #[tokio::test]
    async fn both_kinds_of_addresses_share_a_port() {
        let (port, listeners) = listen(0).unwrap();
        assert!(port != 0 && !listeners.is_empty());
        assert!(listeners.iter().all(|listener| listener.local_addr().unwrap().port() == port));
        assert!(listen(port).is_err());
    }
}
