//! Clients that run without an engine, each with folders of its own.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ldm_engine::{
    HttpTransport, RunningTorrent, TorrentClient, TorrentHost, TorrentJob, TorrentNetwork, TorrentOutcome,
    TorrentPhase, TorrentPlace, TorrentSettings, TorrentTraffic,
};
use ldm_testserver::torrent::TestTorrent;
use ldm_torrent::{Client, Options};
use tempfile::TempDir;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::sleep;

pub const KB: u64 = 1024;
pub const MB: u64 = 1024 * KB;
const PATIENCE: Duration = Duration::from_secs(20);

pub fn run(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(90), test).await.expect("the test hangs")
    });
    runtime.shutdown_timeout(Duration::from_secs(1));
}

/// Neither the DHT nor calls into the network of whoever runs the tests.
pub fn quiet() -> Options {
    Options { bootstrap: Arc::new([]), local_discovery: false }
}

#[derive(Default)]
struct Host {
    phases: Mutex<Vec<TorrentPhase>>,
    resume: Mutex<Option<Vec<u8>>>,
    name: Mutex<Option<String>>,
    is_full: AtomicBool,
}

impl TorrentHost for Host {
    fn enter(&self, phase: TorrentPhase) {
        self.phases.lock().unwrap().push(phase);
    }

    fn save(&self, resume: Vec<u8>) -> io::Result<()> {
        // Only once, so that the last save works again.
        if self.is_full.swap(false, Ordering::Relaxed) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        *self.resume.lock().unwrap() = Some(resume);
        Ok(())
    }

    fn rename(&self, name: &str) -> io::Result<()> {
        *self.name.lock().unwrap() = Some(name.to_owned());
        Ok(())
    }
}

/// One user of one torrent.
pub struct User {
    pub client: Client,
    pub folder: TempDir,
    pub content: Vec<u8>,
    pub name: String,
    pub selected: Option<Vec<u32>>,
    pub peers: Vec<SocketAddr>,
    pub only_seed: bool,
    pub traffic: Arc<TorrentTraffic>,
    pub settings: watch::Sender<TorrentSettings>,
    pub trackers: watch::Sender<Arc<[String]>>,
    host: Arc<Host>,
    session: Option<Session>,
}

struct Session {
    running: Arc<dyn RunningTorrent>,
    stop: watch::Sender<bool>,
    task: JoinHandle<TorrentOutcome>,
}

impl User {
    pub fn new(torrent: &TestTorrent) -> Self {
        Self::with(torrent.name.clone(), torrent.content(), quiet())
    }

    pub fn with(name: String, content: Vec<u8>, options: Options) -> Self {
        // Only tests need to know the port in advance.
        let port = std::net::TcpListener::bind("0.0.0.0:0").unwrap().local_addr().unwrap().port();
        Self {
            client: Client::new(options),
            folder: tempfile::tempdir().unwrap(),
            content,
            name,
            selected: None,
            peers: Vec::new(),
            only_seed: false,
            traffic: Arc::new(TorrentTraffic::unlimited()),
            settings: watch::Sender::new(TorrentSettings { port, upnp: false }),
            trackers: watch::Sender::new(Arc::default()),
            host: Arc::default(),
            session: None,
        }
    }

    /// Has all files already.
    pub fn seed(torrent: &TestTorrent) -> Self {
        let user = Self::new(torrent);
        torrent.write_files(user.folder.path());
        user
    }

    pub fn address(&self) -> SocketAddr {
        ([127, 0, 0, 1], self.settings.borrow().port).into()
    }

    pub fn network(&self) -> TorrentNetwork {
        TorrentNetwork {
            transport: Arc::new(HttpTransport::new()),
            settings: self.settings.subscribe(),
            trackers: self.trackers.subscribe(),
            cache: self.folder.path().join("cache"),
        }
    }

    pub fn place(&self) -> TorrentPlace {
        TorrentPlace {
            content: self.content.clone().into(),
            directory: self.folder.path().to_owned(),
            name: self.name.clone(),
            selected: self.selected.clone(),
            resume: self.host.resume.lock().unwrap().clone(),
        }
    }

    pub fn start(&mut self) {
        let (stop, stopped) = watch::channel(false);
        self.host.phases.lock().unwrap().clear();
        let (running, run) = self.client.start(TorrentJob {
            place: self.place(),
            peers: self.peers.clone(),
            only_seed: self.only_seed,
            uploaded: 0,
            host: self.host.clone(),
            traffic: self.traffic.clone(),
            network: self.network(),
            stop: stopped,
        });
        self.session = Some(Session { running, stop, task: tokio::spawn(run) });
    }

    pub fn started(mut self) -> Self {
        self.start();
        self
    }

    pub fn knows(mut self, others: &[&User]) -> Self {
        self.peers.extend(others.iter().map(|other| other.address()));
        self
    }

    pub fn running(&self) -> &Arc<dyn RunningTorrent> {
        &self.session.as_ref().unwrap().running
    }

    pub async fn stop(&mut self) {
        let session = self.session.take().unwrap();
        session.stop.send_replace(true);
        assert!(matches!(session.task.await.unwrap(), TorrentOutcome::Stopped));
    }

    /// As if the process had been killed.
    pub async fn crash(&mut self) {
        let session = self.session.take().unwrap();
        session.task.abort();
        let _ = session.task.await;
    }

    /// The next save fails for lack of space.
    pub fn fill_disk(&self) {
        self.host.is_full.store(true, Ordering::Relaxed);
    }

    pub async fn failure(&mut self) -> String {
        match self.session.take().unwrap().task.await.unwrap() {
            TorrentOutcome::Failed(message) => message,
            TorrentOutcome::Stopped => panic!("it was only stopped"),
        }
    }

    pub fn phases(&self) -> Vec<TorrentPhase> {
        self.host.phases.lock().unwrap().clone()
    }

    pub fn is_complete(&self) -> bool {
        self.phases().last() == Some(&TorrentPhase::Complete)
    }

    pub async fn complete(&self) {
        self.wait("completion", |user| user.is_complete()).await;
    }

    pub async fn progress(&self, bytes: u64) {
        self.wait(&format!("{bytes} bytes"), |user| user.running().numbers().downloaded >= bytes).await;
    }

    pub async fn wait(&self, what: &str, condition: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !condition(self) {
            let numbers = self.session.as_ref().map(|session| session.running.numbers());
            assert!(start.elapsed() < PATIENCE, "waited in vain for {what}: {numbers:?} {:?}", self.phases());
            sleep(Duration::from_millis(10)).await;
        }
    }

    pub fn files(&self) -> Vec<String> {
        let mut found = files_below(self.folder.path());
        found.retain(|name| !name.starts_with("cache"));
        found
    }
}

pub fn files_below(folder: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    list(folder.to_owned(), "", &mut found);
    found.sort();
    found
}

fn list(folder: PathBuf, prefix: &str, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let path = format!("{prefix}{}", entry.file_name().to_str().unwrap());
        match entry.file_type().unwrap().is_dir() {
            true => list(entry.path(), &format!("{path}/"), found),
            false => found.push(path),
        }
    }
}
