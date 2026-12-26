//! Runs a single torrent without the engine, to try the client against others.
//!
//! Prints one line of JSON per second, and ends when standard input closes or, with `--leave`, when
//! the torrent is complete.

use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ldm_engine::{
    HttpTransport, TorrentClient, TorrentHost, TorrentJob, TorrentNetwork, TorrentOutcome, TorrentPhase,
    TorrentPlace, TorrentSettings, TorrentTraffic, files,
};
use ldm_torrent::{Client, Options};
use tokio::sync::watch;

struct Host {
    resume: PathBuf,
    phase: Mutex<TorrentPhase>,
}

impl TorrentHost for Host {
    fn enter(&self, phase: TorrentPhase) {
        *self.phase.lock().unwrap() = phase;
    }

    fn save(&self, resume: Vec<u8>) -> io::Result<()> {
        files::write_private(&self.resume, &resume)
    }

    fn rename(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::main(worker_threads = 2)]
async fn main() {
    let mut options = Options { bootstrap: Arc::new([]), local_discovery: false };
    let (mut peers, mut port, mut leaves, mut most) = (Vec::new(), 0, false, u64::MAX);
    let mut selected = None;
    let mut rest = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().expect("a value");
        match argument.as_str() {
            "--peer" => peers.push(value().parse().expect("an address")),
            "--port" => port = value().parse().expect("a port"),
            "--files" => {
                selected = Some(value().split(',').map(|file| file.parse().expect("a number")).collect())
            }
            "--most" => most = value().parse().expect("a number of bytes"),
            "--public" => options = Options::default(),
            "--leave" => leaves = true,
            _ => rest.push(argument),
        }
    }
    let [source, directory] = rest.try_into().expect("a torrent and a folder");
    let directory = PathBuf::from(directory);
    let started = Instant::now();
    let client = Client::new(options);
    let settings = watch::Sender::new(TorrentSettings { port, upnp: false });
    let network = TorrentNetwork {
        transport: Arc::new(HttpTransport::new()),
        settings: settings.subscribe(),
        trackers: watch::channel(Arc::default()).1,
        cache: directory.clone(),
    };
    let content = if source.starts_with("magnet:") {
        if let Err(error) = client.read_magnet(&source) {
            println!(r#"{{"failure":"{error}"}}"#);
            return;
        }
        let resolved = client.resolve(&source, network.clone()).await;
        println!(r#"{{"resolved":{:.1}}}"#, started.elapsed().as_secs_f64());
        peers.extend(resolved.peers);
        resolved.content
    } else {
        std::fs::read(&source).expect("a readable file").into()
    };
    let facts = match client.read(&content) {
        Ok(facts) => facts,
        Err(error) => {
            println!(r#"{{"failure":"{error}"}}"#);
            return;
        }
    };
    let host = Arc::new(Host {
        resume: directory.join(format!("{}.resume", facts.info_hash)),
        phase: Mutex::new(TorrentPhase::Connecting),
    });
    let traffic = Arc::new(TorrentTraffic::unlimited());
    let (stop, stopped) = watch::channel(false);
    let (running, run) = client.start(TorrentJob {
        place: TorrentPlace {
            content,
            directory,
            name: files::sanitize(&facts.name).unwrap_or(facts.info_hash),
            selected,
            resume: std::fs::read(&host.resume).ok(),
        },
        peers,
        only_seed: false,
        uploaded: 0,
        host: host.clone(),
        traffic: traffic.clone(),
        network,
        stop: stopped,
    });
    let run = tokio::spawn(run);
    std::thread::spawn(move || {
        let _ = io::stdin().read_to_end(&mut Vec::new());
        stop.send_replace(true);
        // Keeps the channel open until the process ends.
        std::thread::park();
    });
    let mut clients = std::collections::BTreeSet::new();
    let mut last = 0;
    let report = async {
        loop {
            let (numbers, insight) = (running.numbers(), running.insight());
            let phase = *host.phase.lock().unwrap();
            clients.extend(insight.peers.iter().map(|peer| peer.client.clone()));
            let received = traffic.received();
            println!(
                r#"{{"time":{:.1},"phase":"{phase:?}","downloaded":{},"total":{},"received":{received},"speed":{},"sent":{},"peers":{},"sources":{},"known":{},"clients":{:?},"problem":{:?}}}"#,
                started.elapsed().as_secs_f64(),
                numbers.downloaded,
                numbers.total,
                received - std::mem::replace(&mut last, received),
                traffic.sent(),
                numbers.peers,
                numbers.sources,
                insight.known_peers,
                clients.iter().collect::<Vec<_>>(),
                numbers.problem.unwrap_or_default(),
            );
            if (leaves && phase == TorrentPhase::Complete) || received >= most {
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    tokio::select! {
        () = report => {}
        outcome = run => match outcome.expect("no panic") {
            TorrentOutcome::Stopped => println!(r#"{{"stopped":true}}"#),
            TorrentOutcome::Failed(error) => println!(r#"{{"failure":"{error}"}}"#),
        },
    }
    std::process::exit(0);
}
