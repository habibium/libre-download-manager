//! Keeps looking for other users of one torrent, in every way that it allows.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

use crate::metainfo::InfoHash;
use crate::network::Network;
use crate::tracker::{self, Announce, Event};
use crate::{lsd, random};

const MIN_INTERVAL: Duration = Duration::from_secs(60);
const MAX_INTERVAL: Duration = Duration::from_secs(60 * 60);
const DEFAULT_INTERVAL: Duration = Duration::from_secs(30 * 60);
const FIRST_PAUSE: Duration = Duration::from_secs(15);
const DHT_INTERVAL: Duration = Duration::from_secs(10 * 60);
/// The first answers of the DHT are often incomplete.
const DHT_FIRST_INTERVAL: Duration = Duration::from_secs(60);
const FAREWELL: Duration = Duration::from_millis(1500);

/// What trackers want to know.
#[derive(Default)]
pub struct Account {
    pub uploaded: AtomicU64,
    pub downloaded: AtomicU64,
    pub left: AtomicU64,
}

/// Where users go that were found. Those of trackers are apart, as only they may be asked for
/// private torrents.
#[derive(Clone)]
pub struct Found {
    pub by_trackers: mpsc::Sender<Vec<SocketAddr>>,
    pub by_others: mpsc::Sender<Vec<SocketAddr>>,
}

pub struct Discovery {
    shared: Arc<Shared>,
    is_complete: watch::Sender<bool>,
    _tasks: JoinSet<()>,
}

struct Shared {
    network: Arc<Network>,
    hash: InfoHash,
    account: Arc<Account>,
    key: u32,
    is_quiet: bool,
    /// Trackers that know about us.
    working: Mutex<Vec<String>>,
    /// Why trackers do not help, if none of them does.
    problem: Mutex<Option<String>>,
    found: Found,
}

pub struct Request {
    pub hash: InfoHash,
    pub trackers: Vec<Vec<String>>,
    /// Nobody but the trackers may know about it.
    pub is_private: bool,
    pub account: Arc<Account>,
    pub is_complete: bool,
    /// Only trackers hear of us, since it may still turn out to be private.
    pub is_quiet: bool,
}

impl Discovery {
    pub fn start(network: Arc<Network>, request: Request, found: Found) -> Self {
        let (is_complete, completion) = watch::channel(request.is_complete);
        let shared = Arc::new(Shared {
            network,
            hash: request.hash,
            account: request.account,
            key: u32::from_ne_bytes(random::bytes()),
            working: Mutex::default(),
            problem: Mutex::default(),
            found,
            is_quiet: request.is_quiet,
        });
        let mut tasks = JoinSet::new();
        for tier in request.trackers {
            tasks.spawn(shared.clone().follow_trackers(tier, completion.clone()));
        }
        if !request.is_private {
            tasks.spawn(shared.clone().follow_dht());
            tasks.spawn(shared.clone().follow_neighbours());
        }
        Self { shared, is_complete, _tasks: tasks }
    }

    pub fn completed(&self) {
        self.is_complete.send_replace(true);
    }

    pub fn problem(&self) -> Option<String> {
        self.shared.problem.lock().unwrap().clone()
    }

    /// Lets the trackers forget us. They count what private communities look at.
    pub async fn say_goodbye(self) {
        let Self { shared, _tasks: mut tasks, .. } = self;
        tasks.abort_all();
        let mut farewells = JoinSet::new();
        for url in std::mem::take(&mut *shared.working.lock().unwrap()) {
            let shared = shared.clone();
            farewells.spawn(async move { shared.ask(&url, Event::Stopped).await.map(|_| ()) });
        }
        let _ = timeout(FAREWELL, async { while farewells.join_next().await.is_some() {} }).await;
    }
}

impl Shared {
    async fn ask(&self, url: &str, event: Event) -> Result<tracker::Answer, String> {
        let announce = Announce {
            info_hash: self.hash,
            peer_id: self.network.peer_id,
            port: *self.network.port.borrow(),
            uploaded: self.account.uploaded.load(Ordering::Relaxed),
            downloaded: self.account.downloaded.load(Ordering::Relaxed),
            left: self.account.left.load(Ordering::Relaxed),
            event,
            key: self.key,
        };
        tracker::announce(&self.network.environment.transport, url, &announce).await
    }

    /// One tracker of a tier is enough; the others stand in for it.
    async fn follow_trackers(self: Arc<Self>, mut tier: Vec<String>, mut completion: watch::Receiver<bool>) {
        self.network.wait_for_port().await;
        let mut event = Event::Started;
        let mut pause = FIRST_PAUSE;
        loop {
            let mut answer = None;
            for index in 0..tier.len() {
                match self.ask(&tier[index], event).await {
                    Ok(found) => {
                        let url = tier.remove(index);
                        tier.insert(0, url);
                        answer = Some(found);
                        break;
                    }
                    Err(reason) => self.report(&tier[index], reason),
                }
            }
            let wait = match answer {
                Some(answer) => {
                    event = Event::None;
                    pause = FIRST_PAUSE;
                    *self.problem.lock().unwrap() = None;
                    {
                        let mut working = self.working.lock().unwrap();
                        if !working.contains(&tier[0]) {
                            working.push(tier[0].clone());
                        }
                    }
                    if !answer.peers.is_empty() && self.found.by_trackers.send(answer.peers).await.is_err() {
                        return;
                    }
                    answer.interval.unwrap_or(DEFAULT_INTERVAL).clamp(MIN_INTERVAL, MAX_INTERVAL)
                }
                None => {
                    pause = (pause * 2).min(MAX_INTERVAL / 2);
                    pause
                }
            };
            let was_complete = *completion.borrow_and_update();
            tokio::select! {
                () = sleep(wait) => {}
                Ok(()) = completion.changed(), if !was_complete => event = Event::Completed,
            }
        }
    }

    fn report(&self, url: &str, reason: String) {
        if self.working.lock().unwrap().is_empty() {
            let host = url::Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned));
            *self.problem.lock().unwrap() = Some(format!("tracker {}: {reason}", host.unwrap_or_default()));
        }
    }

    async fn follow_dht(self: Arc<Self>) {
        let port = self.network.wait_for_port().await;
        let instances = self.network.dht().await;
        let mut pause = DHT_FIRST_INTERVAL;
        while !instances.is_empty() {
            for dht in instances {
                let port = Some(port).filter(|port| *port != 0 && !self.is_quiet);
                dht.find(self.hash, port, self.found.by_others.clone()).await;
            }
            sleep(pause).await;
            pause = DHT_INTERVAL;
        }
    }

    async fn follow_neighbours(self: Arc<Self>) {
        let port = self.network.wait_for_port().await;
        let Some(local) = self.network.local_peers().await else { return };
        local.follow(self.hash, self.found.by_others.clone());
        if port == 0 || self.is_quiet {
            return;
        }
        loop {
            local.call(self.hash, port).await;
            sleep(lsd::INTERVAL).await;
        }
    }
}
