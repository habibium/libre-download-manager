//! The engine's part of torrents, with a client that does what the test says.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ldm_engine::types::{
    AddRequest, DownloadId, DownloadInfo, DownloadState, Kind, Peer, Priority, TimeWindow, TorrentFile,
    WhenDone,
};
use ldm_engine::{
    BoxFuture, Clock, Engine, EngineConfig, Error, MagnetFacts, Resolved, RunningTorrent, SystemClock,
    TorrentClient, TorrentFacts, TorrentHost, TorrentInsight, TorrentJob, TorrentNetwork, TorrentNumbers,
    TorrentOutcome, TorrentPatience, TorrentPhase, TorrentPlace, TorrentTraffic, files,
};
use ldm_testserver::torrent::base64;
use ldm_testserver::{Body, Content, Resource, TestServer};
use tokio::sync::watch;
use tokio::time::sleep;

use crate::support::*;

/// `torrent NAME SIZE…`: a folder with files of these sizes, or a single file.
#[derive(Debug, Default)]
struct Fake {
    runs: Mutex<Vec<Arc<Run>>>,
    searches: AtomicUsize,
    /// What somebody has behind any magnet link.
    behind: Mutex<Option<String>>,
    deleted: Mutex<Vec<(String, bool)>>,
    /// The drive does not answer, so nothing comes to an end.
    is_hanging: Arc<AtomicBool>,
    while_starting: Mutex<Option<Hook>>,
}

struct Hook(Box<dyn FnOnce() + Send>);

impl std::fmt::Debug for Hook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hook")
    }
}

struct Run {
    place: TorrentPlace,
    only_seed: bool,
    uploaded: u64,
    host: Arc<dyn TorrentHost>,
    traffic: Arc<TorrentTraffic>,
    stop: watch::Receiver<bool>,
    numbers: Mutex<TorrentNumbers>,
    selected: Mutex<Option<Vec<u32>>>,
    max_sources: AtomicU32,
}

impl std::fmt::Debug for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.numbers.lock().unwrap().fmt(f)
    }
}

impl Run {
    fn is_over(&self) -> bool {
        *self.stop.borrow()
    }

    async fn receive(&self, bytes: u64) {
        self.traffic.receive(bytes as usize).await;
        self.numbers.lock().unwrap().downloaded += bytes;
    }

    fn complete(&self) {
        {
            let mut numbers = self.numbers.lock().unwrap();
            numbers.downloaded = numbers.total;
        }
        self.host.enter(TorrentPhase::Complete);
    }
}

impl RunningTorrent for Run {
    fn numbers(&self) -> TorrentNumbers {
        self.numbers.lock().unwrap().clone()
    }

    fn insight(&self) -> TorrentInsight {
        let peer = Peer { address: "1.2.3.4:5".into(), client: "Fake 1".into(), ..Peer::default() };
        TorrentInsight { map: vec![7; 256], downloaded: vec![1, 2, 3], peers: vec![peer], known_peers: 9 }
    }

    fn select(&self, files: Vec<u32>) {
        *self.selected.lock().unwrap() = Some(files);
    }

    fn limit_sources(&self, count: u32) {
        self.max_sources.store(count, Ordering::Relaxed);
    }
}

fn sizes(files: &[TorrentFile], selected: Option<&[u32]>) -> u64 {
    files.iter().filter(|file| selected.is_none_or(|s| s.contains(&file.index))).map(|file| file.size).sum()
}

impl TorrentClient for Fake {
    fn read(&self, content: &[u8]) -> Result<TorrentFacts, String> {
        let text = std::str::from_utf8(content).map_err(|_| "not a torrent")?;
        let mut words = text.split(' ');
        words.next().filter(|word| *word == "torrent").ok_or("not a torrent")?;
        let name = words.next().unwrap().to_owned();
        let files: Vec<TorrentFile> = words
            .enumerate()
            .map(|(index, size)| TorrentFile {
                index: index as u32,
                path: format!("{index}.bin"),
                size: size.parse().unwrap(),
                ..TorrentFile::default()
            })
            .collect();
        Ok(TorrentFacts {
            info_hash: format!("hash-of-{name}"),
            name,
            is_file: files.len() == 1,
            files,
            trackers: vec!["https://t.example/secret/announce".into()],
            piece_length: 16384,
            pieces: 5,
            is_private: false,
        })
    }

    fn read_magnet(&self, link: &str) -> Result<MagnetFacts, String> {
        let name = link.strip_prefix("magnet:?").ok_or("not a magnet link")?;
        Ok(MagnetFacts {
            info_hash: format!("hash-of-{name}"),
            name: Some(name.into()),
            ..MagnetFacts::default()
        })
    }

    fn resolve(&self, _: &str, _: TorrentNetwork) -> BoxFuture<'static, Resolved> {
        self.searches.fetch_add(1, Ordering::Relaxed);
        let behind = self.behind.lock().unwrap().clone();
        Box::pin(async move {
            match behind {
                Some(content) => Resolved { content: content.into_bytes().into(), peers: vec![] },
                None => std::future::pending().await,
            }
        })
    }

    fn start(&self, job: TorrentJob) -> (Arc<dyn RunningTorrent>, BoxFuture<'static, TorrentOutcome>) {
        let hook = self.while_starting.lock().unwrap().take();
        if let Some(Hook(hook)) = hook {
            hook();
        }
        let facts = self.read(&job.place.content).unwrap();
        let total = sizes(&facts.files, job.place.selected.as_deref());
        let downloaded = job.place.resume.as_ref().map_or(0, |resume| resume.len() as u64);
        let numbers = TorrentNumbers { total, downloaded, ..TorrentNumbers::default() };
        let run = Arc::new(Run {
            place: job.place,
            only_seed: job.only_seed,
            uploaded: job.uploaded,
            host: job.host,
            traffic: job.traffic,
            stop: job.stop.clone(),
            numbers: Mutex::new(numbers),
            selected: Mutex::default(),
            max_sources: AtomicU32::new(0),
        });
        self.runs.lock().unwrap().push(run.clone());
        let (handle, mut stop) = (run.clone(), job.stop);
        let is_hanging = self.is_hanging.clone();
        let work = async move {
            handle.host.enter(if handle.only_seed {
                TorrentPhase::Complete
            } else {
                TorrentPhase::Downloading
            });
            let _ = stop.wait_for(|stop| *stop).await;
            while is_hanging.load(Ordering::Relaxed) {
                sleep(Duration::from_millis(10)).await;
            }
            let saved = vec![b'x'; handle.numbers().downloaded as usize];
            let host = handle.host.clone();
            tokio::task::spawn_blocking(move || host.save(saved)).await.unwrap().unwrap();
            TorrentOutcome::Stopped
        };
        (run, Box::pin(work))
    }

    fn describe(&self, place: &TorrentPlace) -> TorrentInsight {
        let count = place.resume.as_ref().map_or(0, |resume| resume.len() as u64);
        TorrentInsight { map: vec![3; 256], downloaded: vec![count, 0, 0], ..TorrentInsight::default() }
    }

    fn delete(&self, place: &TorrentPlace, finished: bool) -> io::Result<()> {
        self.deleted.lock().unwrap().push((place.name.clone(), finished));
        let _ = fs::remove_dir_all(place.directory.join(&place.name));
        let _ = fs::remove_file(place.directory.join(files::part_name(&place.name)));
        Ok(())
    }
}

struct Bench {
    fake: Arc<Fake>,
    engine: Engine,
    root: std::path::PathBuf,
    server: TestServer,
    clock: Arc<dyn Clock>,
}

fn config_with(root: &Path, fake: &Arc<Fake>) -> EngineConfig {
    let mut config = config(root);
    config.torrents = Some(fake.clone());
    config.torrent_patience =
        TorrentPatience { download: Duration::from_millis(700), seeding: Duration::from_millis(1500) };
    config
}

impl Bench {
    async fn new() -> Self {
        Self::at(Arc::new(SystemClock)).await
    }

    async fn at(clock: Arc<dyn Clock>) -> Self {
        let (root, fake) = (new_root(), Arc::new(Fake::default()));
        let config = EngineConfig { clock: clock.clone(), ..config_with(&root, &fake) };
        let engine = Engine::open(config).await.unwrap();
        Self { fake, engine, root, server: TestServer::start().await, clock }
    }

    async fn reopen(&mut self) {
        self.engine.shutdown().await;
        let config = EngineConfig { clock: self.clock.clone(), ..config_with(&self.root, &self.fake) };
        self.engine = Engine::open(config).await.unwrap();
    }

    async fn add(&self, text: &str) -> DownloadId {
        self.add_with(text, |_| {}).await
    }

    async fn add_with(&self, text: &str, change: impl FnOnce(&mut AddRequest)) -> DownloadId {
        let mut request = AddRequest { torrent: Some(base64(text.as_bytes())), ..AddRequest::default() };
        change(&mut request);
        self.engine.add(request).await.unwrap().id
    }

    async fn state(&self, id: DownloadId, state: DownloadState) -> DownloadInfo {
        wait_on(&self.engine, id, &format!("{state:?}"), |info| info.state == state).await
    }

    /// The latest run, once there are so many.
    async fn run(&self, count: usize) -> Arc<Run> {
        eventually(&format!("{count} runs"), || self.fake.runs.lock().unwrap().len() >= count).await;
        self.fake.runs.lock().unwrap()[count - 1].clone()
    }

    fn downloads(&self) -> std::path::PathBuf {
        self.root.join("downloads")
    }
}

#[test]
fn a_torrent_is_a_download_like_others() {
    run(async {
        let b = Bench::new().await;
        let id = b.add("torrent Things 100 200 700").await;
        let run = b.run(1).await;
        let info = b.state(id, DownloadState::Downloading).await;
        assert_eq!((info.kind, info.total, info.resumable), (Kind::Torrent, Some(1000), Some(true)));
        assert_eq!(info.path(), b.downloads().join("Things"));
        assert!(b.downloads().join("Things").is_dir(), "the name is reserved");
        run.receive(400).await;
        {
            let mut numbers = run.numbers.lock().unwrap();
            (numbers.peers, numbers.sources) = (5, 2);
        }
        let info = wait_on(&b.engine, id, "progress", |info| info.speed > 0).await;
        assert_eq!((info.downloaded, info.connections, info.sources), (400, 5, 2));
        assert_eq!(b.engine.pause(id).await.unwrap().state, DownloadState::Paused);
        assert_eq!(b.engine.get(id).unwrap().downloaded, 400);
        b.engine.resume(id).await.unwrap();
        let run = b.run(2).await;
        assert_eq!(run.place.resume.as_ref().unwrap().len(), 400);
        run.traffic.send(300).await;
        run.complete();
        let info = b.state(id, DownloadState::Seeding).await;
        assert!(info.verified && info.finished_at.is_some() && info.error.is_none());
        assert_eq!((info.downloaded, info.uploaded), (1000, 300));
        assert!(info.text.summary.contains("300 B sent"), "{}", info.text.summary);
        assert!(b.engine.is_busy());
        assert_eq!(b.engine.pause(id).await.unwrap().state, DownloadState::Completed);
        assert_eq!(b.engine.get(id).unwrap().uploaded, 300);
        assert!(!b.engine.is_busy());
        sleep(Duration::from_millis(1200)).await;
        let stats = b.engine.stats().await;
        assert_eq!((stats.total_downloaded, stats.total_uploaded, stats.total_files), (400, 300, 1));
        assert!(stats.upload_history.iter().any(|&speed| speed > 0));
    });
}

#[test]
fn details_show_files_and_users() {
    run(async {
        let b = Bench::new().await;
        let id = b.add_with("torrent Things 100 200 700", |request| request.files = Some(vec![2, 0])).await;
        b.run(1).await;
        let details = b.engine.details(id).unwrap();
        assert_eq!(details.map, [7; 256]);
        let torrent = details.torrent.unwrap();
        assert_eq!(torrent.info_hash, "hash-of-Things");
        let files: Vec<_> =
            torrent.files.iter().map(|file| (file.selected, file.downloaded, file.size)).collect();
        assert_eq!(files, [(true, 1, 100), (false, 2, 200), (true, 3, 700)]);
        assert_eq!((torrent.peers[0].client.as_str(), torrent.known_peers), ("Fake 1", 9));
        assert_eq!(torrent.trackers, ["https://t.example"], "the key of the user stays secret");
        b.engine.pause(id).await.unwrap();
        let details = b.engine.details(id).unwrap();
        assert_eq!(details.map, [3; 256]);
        assert!(details.torrent.unwrap().peers.is_empty());
    });
}

#[test]
fn seeding_takes_no_place_and_ends_at_the_ratio() {
    run(async {
        let b = Bench::new().await;
        b.engine
            .update_settings(patch(|p| (p.max_concurrent, p.seed_ratio) = (Some(1), Some(150))))
            .await
            .unwrap();
        let first = b.add("torrent First 1000").await;
        let second = b.add("torrent Second 1000").await;
        let run = b.run(1).await;
        assert_eq!(b.engine.get(second).unwrap().state, DownloadState::Queued);
        run.complete();
        b.state(second, DownloadState::Downloading).await;
        assert_eq!(b.engine.get(first).unwrap().state, DownloadState::Seeding);
        run.traffic.send(1400).await;
        sleep(Duration::from_millis(1100)).await;
        assert_eq!(b.engine.get(first).unwrap().state, DownloadState::Seeding);
        run.traffic.send(100).await;
        let info = b.state(first, DownloadState::Completed).await;
        assert_eq!(info.uploaded, 1500);
    });
}

#[test]
fn seeding_ends_at_once_if_the_user_wants_that() {
    run(async {
        let b = Bench::new().await;
        b.engine.update_settings(patch(|p| p.seed_ratio = Some(0))).await.unwrap();
        let id = b.add("torrent First 1000").await;
        b.run(1).await.complete();
        b.state(id, DownloadState::Completed).await;
    });
}

#[test]
fn seeding_ends_when_nobody_wants_anything() {
    run(async {
        let b = Bench::new().await;
        let id = b.add("torrent First 1000").await;
        let run = b.run(1).await;
        run.complete();
        for _ in 0..4 {
            sleep(Duration::from_millis(700)).await;
            run.traffic.send(1).await;
        }
        assert_eq!(b.engine.get(id).unwrap().state, DownloadState::Seeding);
        b.state(id, DownloadState::Completed).await;
    });
}

#[test]
fn seeding_goes_on_after_a_restart_and_a_pause_of_the_network() {
    run(async {
        let mut b = Bench::new().await;
        let id = b.add("torrent First 1000").await;
        let run = b.run(1).await;
        run.complete();
        run.traffic.send(250).await;
        b.engine.hold().await;
        let info = b.engine.get(id).unwrap();
        assert_eq!((info.state, info.uploaded), (DownloadState::Seeding, 250));
        assert!(run.is_over());
        b.engine.release();
        let run = b.run(2).await;
        assert!(run.only_seed);
        assert_eq!(run.uploaded, 250);
        run.traffic.send(250).await;
        b.reopen().await;
        let run = b.run(3).await;
        assert_eq!((run.only_seed, run.uploaded), (true, 500));
        b.engine.hold().await;
        // Not running, but still something that the user can end.
        assert_eq!(b.engine.pause(id).await.unwrap().state, DownloadState::Completed);
    });
}

#[test]
fn nobody_is_online() {
    run(async {
        let b = Bench::new().await;
        b.engine
            .update_settings(patch(|p| (p.max_concurrent, p.max_retries) = (Some(1), Some(2))))
            .await
            .unwrap();
        let id = b.add("torrent Lonely 1000").await;
        let info = b.state(id, DownloadState::Retrying).await;
        assert_eq!(info.error.as_deref(), Some("nobody who has this file is online right now"));
        let run = b.run(1).await;
        run.receive(1).await;
        let info = b.state(id, DownloadState::Downloading).await;
        assert_eq!(info.error, None);
        run.numbers.lock().unwrap().peers = 3;
        let info = b.state(id, DownloadState::Retrying).await;
        assert_eq!(info.error.as_deref(), Some("nobody who is online has the missing parts right now"));

        // Others need not wait for it.
        let file = b.server.mount("/a.bin", Resource::new(Content::new(1, 2 * MB)).throttle(MB));
        let other = b.engine.add(AddRequest::new(file.url())).await.unwrap().id;
        let next = b.state(other, DownloadState::Downloading).await;
        assert!(next.created_at >= info.created_at);
        assert_eq!(b.engine.get(id).unwrap().state, DownloadState::Queued);
        completed(&b.engine, other).await;
        let info = b.state(id, DownloadState::Failed).await;
        assert!(info.error.unwrap().contains("nobody"));
        assert!(!b.engine.is_busy());
    });
}

#[test]
fn a_dead_torrent_does_not_starve_others_by_its_priority() {
    run(async {
        let b = Bench::new().await;
        b.engine
            .update_settings(patch(|p| (p.max_concurrent, p.max_retries) = (Some(1), Some(2))))
            .await
            .unwrap();
        let file = b.server.mount("/a.bin", Resource::new(Content::new(1, 4 * MB)).throttle(MB));
        let other = b.engine.add(AddRequest::new(file.url())).await.unwrap().id;
        b.state(other, DownloadState::Downloading).await;
        let dead = b.add_with("torrent Lonely 1000", |request| request.priority = Priority::High).await;
        b.state(dead, DownloadState::Downloading).await;
        completed(&b.engine, other).await;
        b.state(dead, DownloadState::Failed).await;
        assert!(b.fake.runs.lock().unwrap().len() <= 4, "they take turns, but not all the time");

        // Trying again is a new start.
        b.engine.resume(dead).await.unwrap();
        b.state(dead, DownloadState::Downloading).await;
    });
}

#[test]
fn dead_torrents_give_up_even_if_they_take_turns() {
    run(async {
        let b = Bench::new().await;
        b.engine
            .update_settings(patch(|p| (p.max_concurrent, p.max_retries) = (Some(1), Some(2))))
            .await
            .unwrap();
        for id in [b.add("torrent One 1000").await, b.add("torrent Two 1000").await] {
            b.state(id, DownloadState::Failed).await;
        }
        assert!(!b.engine.is_busy());
    });
}

#[test]
fn a_low_limit_holds_for_many_torrents_together() {
    run_timed(async || {
        let b = Bench::new().await;
        b.engine
            .update_settings(patch(|p| (p.speed_limit, p.max_concurrent) = (Some(16_000), Some(8))))
            .await
            .unwrap();
        let mut runs = Vec::new();
        for n in 0..8 {
            b.add(&format!("torrent T{n} 100000000")).await;
            let run = b.run(n + 1).await;
            run.numbers.lock().unwrap().sources = 1;
            let sender = run.clone();
            tokio::spawn(async move {
                while !sender.is_over() {
                    sender.receive(1024).await
                }
            });
            runs.push(run);
        }
        sleep(Duration::from_secs(3)).await;
        let received = || runs.iter().map(|run| run.traffic.received()).sum::<u64>();
        let before = received();
        sleep(Duration::from_secs(4)).await;
        let speed = (received() - before) / 4;
        assert!((8_000..20_000).contains(&speed), "{speed}");
        b.engine.pause_all().await.unwrap();
    });
}

#[test]
fn a_choice_among_very_many_files_is_cheap() {
    run(async {
        let b = Bench::new().await;
        let count = 100_000;
        let text = format!("torrent Many{}", " 1".repeat(count));
        let files = (0..count as u32).filter(|index| index % 2 == 0).collect();
        let id =
            b.add_with(&text, |request| (request.files, request.start_paused) = (Some(files), true)).await;
        let start = Instant::now();
        let details = b.engine.details(id).unwrap().torrent.unwrap();
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
        assert_eq!(details.files.iter().filter(|file| file.selected).count(), count / 2);
        assert_eq!(b.engine.get(id).unwrap().total, Some(count as u64 / 2));
    });
}

#[test]
fn the_dead_take_turns_whatever_their_priority() {
    run(async {
        let b = Bench::new().await;
        b.engine
            .update_settings(patch(|p| (p.max_concurrent, p.max_retries) = (Some(1), Some(3))))
            .await
            .unwrap();
        b.add_with("torrent High 1000", |request| request.priority = Priority::High).await;
        b.add_with("torrent Low 1000", |request| request.priority = Priority::Low).await;
        b.run(4).await;
        let names: Vec<_> =
            b.fake.runs.lock().unwrap().iter().take(4).map(|run| run.place.name.clone()).collect();
        assert_eq!(names, ["High", "Low", "High", "Low"]);
    });
}

#[test]
fn a_long_comparison_is_no_silence() {
    run(async {
        let b = Bench::new().await;
        let id = b.add("torrent Things 1000").await;
        let run = b.run(1).await;
        run.host.enter(TorrentPhase::Checking);
        b.state(id, DownloadState::Checking).await;
        sleep(Duration::from_millis(1200)).await;
        run.host.enter(TorrentPhase::Downloading);
        b.state(id, DownloadState::Downloading).await;
        sleep(Duration::from_millis(400)).await;
        assert_eq!(b.engine.get(id).unwrap().state, DownloadState::Downloading);
    });
}

#[test]
fn a_choice_reaches_a_torrent_that_is_just_starting() {
    run(async {
        let b = Bench::new().await;
        let id = b.add_with("torrent Things 10 20 30", |request| request.start_paused = true).await;
        let (engine, runtime) = (b.engine.clone(), tokio::runtime::Handle::current());
        let choose = move || {
            let choice = std::thread::spawn(move || runtime.block_on(engine.select_files(id, vec![1])));
            choice.join().unwrap().unwrap();
        };
        // Resuming comes first, so that the choice does not have to wait for its turn.
        let resuming = b.engine.resume(id);
        *b.fake.while_starting.lock().unwrap() = Some(Hook(Box::new(choose)));
        resuming.await.unwrap();
        let run = b.run(1).await;
        eventually("the choice", || *run.selected.lock().unwrap() == Some(vec![1])).await;
    });
}

#[test]
fn a_drive_that_hangs_does_not_block_the_others() {
    run(async {
        let mut b = Bench::new().await;
        b.engine.shutdown().await;
        let mut config = config_with(&b.root, &b.fake);
        config.timing.ending = Duration::from_millis(800);
        b.engine = Engine::open(config).await.unwrap();
        let hanging = b.add("torrent Things 1000").await;
        b.run(1).await;
        let file = b.server.mount("/a.bin", Resource::new(Content::new(1, 50 * MB)).throttle(MB));
        let other = b.engine.add(AddRequest::new(file.url())).await.unwrap().id;
        b.state(other, DownloadState::Downloading).await;

        b.fake.is_hanging.store(true, Ordering::Relaxed);
        let pausing = tokio::spawn({
            let engine = b.engine.clone();
            async move { engine.pause(hanging).await }
        });
        sleep(Duration::from_millis(100)).await;
        let others = async {
            assert_eq!(b.engine.pause(other).await.unwrap().state, DownloadState::Paused);
            b.engine.resume(other).await.unwrap();
            b.add("torrent More 1000").await;
        };
        tokio::time::timeout(Duration::from_millis(400), others).await.expect("they wait for the drive");
        assert!(!pausing.is_finished());
        pausing.await.unwrap().unwrap();
        let error = b.engine.remove(hanging, true).await.unwrap_err();
        assert!(error.to_string().contains("does not respond"), "{error}");
        assert!(b.fake.deleted.lock().unwrap().is_empty());

        b.fake.is_hanging.store(false, Ordering::Relaxed);
        b.state(hanging, DownloadState::Cancelled).await;
        b.engine.remove(hanging, true).await.unwrap();
        assert_eq!(b.fake.deleted.lock().unwrap().len(), 1);
    });
}

/// Two clicks in a row.
#[test]
fn everything_goes_on_if_resuming_follows_at_once() {
    run(async {
        let b = Bench::new().await;
        let id = b.add("torrent Things 1000").await;
        b.run(1).await;
        let (paused, resumed) = tokio::join!(b.engine.pause_all(), b.engine.resume_all());
        paused.unwrap();
        resumed.unwrap();
        b.run(2).await;
        b.state(id, DownloadState::Downloading).await;
    });
}

#[test]
fn a_tracker_may_know_why() {
    run(async {
        let b = Bench::new().await;
        let id = b.add("torrent Lonely 1000").await;
        b.run(1).await.numbers.lock().unwrap().problem = Some("tracker t: it says \"no\"".into());
        let info = b.state(id, DownloadState::Retrying).await;
        assert!(info.error.unwrap().ends_with("right now (tracker t: it says \"no\")"));
    });
}

#[test]
fn magnet_links() {
    run(async {
        let b = Bench::new().await;
        let id = b.engine.add(AddRequest::new("magnet:?Things")).await.unwrap().id;
        let info = b.engine.get(id).unwrap();
        assert_eq!((info.filename.as_str(), info.total, info.kind), ("Things", None, Kind::Torrent));
        assert!(b.engine.select_files(id, vec![0]).await.is_err(), "nobody knows the files yet");
        b.state(id, DownloadState::Retrying).await;
        assert_eq!(b.engine.pause(id).await.unwrap().state, DownloadState::Paused);
        *b.fake.behind.lock().unwrap() = Some("torrent Things 10 20".into());
        b.engine.resume(id).await.unwrap();
        b.run(1).await;
        assert_eq!(b.engine.get(id).unwrap().total, Some(30));
        assert_eq!(b.fake.searches.load(Ordering::Relaxed), 2);
        // Known from now on.
        b.engine.pause(id).await.unwrap();
        b.engine.resume(id).await.unwrap();
        b.run(2).await;
        assert_eq!(b.fake.searches.load(Ordering::Relaxed), 2);
    });
}

#[test]
fn looking_before_adding_fetches_nothing_twice() {
    run(async {
        let b = Bench::new().await;
        let looking = b.engine.inspect_torrent(Some("magnet:?Things".into()), None);
        assert!(tokio::time::timeout(Duration::from_millis(200), looking).await.is_err());
        *b.fake.behind.lock().unwrap() = Some("torrent Things 10 20".into());
        let preview = b.engine.inspect_torrent(Some("magnet:?Things".into()), None).await.unwrap();
        assert_eq!((preview.name.as_str(), preview.total, preview.files.len()), ("Things", 30, 2));
        b.engine.inspect_torrent(Some("magnet:?Things".into()), None).await.unwrap();
        let request = AddRequest { files: Some(vec![1]), ..AddRequest::new("magnet:?Things") };
        let id = b.engine.add(request).await.unwrap().id;
        assert_eq!(b.run(1).await.place.selected, Some(vec![1]));
        assert_eq!(b.engine.get(id).unwrap().total, Some(20));
        assert_eq!(b.fake.searches.load(Ordering::Relaxed), 2);

        let file = b.server.mount("/get", torrent_file("torrent Other 5"));
        b.engine.inspect_torrent(Some(file.url()), None).await.unwrap();
        let id = b.engine.add(AddRequest::new(file.url())).await.unwrap().id;
        assert_eq!(b.engine.get(id).unwrap().kind, Kind::Torrent);
        assert_eq!(file.hits().len(), 1);
        assert!(b.engine.inspect_torrent(None, None).await.is_err());
        assert!(b.engine.inspect_torrent(None, Some(base64(b"junk"))).await.is_err());
    });
}

/// Phones poll the engine from a thread of their own, without a Tokio runtime around it.
#[test]
fn torrents_do_not_need_the_runtime_of_the_caller() {
    run(async {
        let b = Bench::new().await;
        *b.fake.behind.lock().unwrap() = Some("torrent Things 10 20".into());
        let file = b.server.mount("/get", torrent_file("torrent Other 5"));
        let (engine, link) = (b.engine.clone(), file.url());
        let (done, finished) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let look = |link: &str| wait(engine.inspect_torrent(Some(link.into()), None)).unwrap().name;
            let names = [look("magnet:?Things"), look(&link)];
            let added =
                ["magnet:?Things", &link].map(|link| wait(engine.add(AddRequest::new(link))).unwrap());
            wait(engine.select_files(added[0].id, vec![1])).unwrap();
            let _ = done.send((names, added.map(|info| info.kind)));
        });
        let (names, kinds) = finished.await.expect("the thread has panicked");
        assert_eq!((names, kinds), (["Things".into(), "Other".into()], [Kind::Torrent; 2]));
    });
}

/// Polls on this thread and nothing else.
fn wait<T>(future: impl Future<Output = T>) -> T {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut context = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            std::task::Poll::Ready(value) => return value,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

fn torrent_file(content: &str) -> Resource {
    let mut resource = Resource::new(Content::new(1, 1));
    resource.body = Body::Bytes(content.as_bytes().into());
    resource
}

#[test]
fn links_to_torrent_files() {
    run(async {
        let b = Bench::new().await;
        let by_type = torrent_file("torrent One 10").content_type("application/x-bittorrent");
        let by_type = b.server.mount("/download", by_type);
        let by_name = b.server.mount("/two.torrent", torrent_file("torrent Two 10 20"));
        let request = AddRequest { cookies: Some("login=1".into()), ..AddRequest::new(by_type.url()) };
        let one = b.engine.add(request).await.unwrap().id;
        b.run(1).await;
        assert_eq!(by_type.hits()[0].request.header("cookie"), Some("login=1"));
        let info = b.engine.get(one).unwrap();
        assert_eq!((info.kind, info.filename.as_str()), (Kind::Torrent, "One"));
        let request = AddRequest {
            verify: true,
            filename: Some("two.torrent".into()),
            ..AddRequest::new(by_name.url())
        };
        let info = b.engine.add(request).await.unwrap();
        assert_eq!((info.kind, info.filename.as_str()), (Kind::Torrent, "Two"));
        b.run(2).await;
        assert_eq!(
            files_in(&b.downloads()),
            ["One.part", "Two"],
            "the torrent files themselves are not kept"
        );

        // The same thing by another way.
        let copy = b.server.mount("/copy.torrent", torrent_file("torrent Two 10 20"));
        let id = b.engine.add(AddRequest::new(copy.url())).await.unwrap().id;
        let info = b.state(id, DownloadState::Failed).await;
        assert_eq!(info.error.as_deref(), Some("this torrent is in the list already"));
        // Something else that only has the name.
        let page = b.server.mount("/three.torrent", torrent_file("<html>"));
        let request = AddRequest { verify: true, ..AddRequest::new(page.url()) };
        assert!(matches!(b.engine.add(request).await, Err(Error::Rejected(_))));
    });
}

#[test]
fn the_same_torrent_twice() {
    run(async {
        let b = Bench::new().await;
        let id = b.add("torrent Things 10").await;
        assert_eq!(b.add("torrent Things 10").await, id);
        assert_eq!(b.engine.add(AddRequest::new("magnet:?Things")).await.unwrap().id, id);
        b.engine.pause(id).await.unwrap();
        b.add("torrent Things 10").await;
        assert_eq!(b.engine.get(id).unwrap().state, DownloadState::Paused);
        b.engine.cancel(id).await.unwrap();
        assert_eq!(b.add("torrent Things 10").await, id);
        assert!(b.engine.get(id).unwrap().state.is_active());
        assert_eq!(b.engine.list().len(), 1);
    });
}

#[test]
fn files_can_be_chosen_at_any_time() {
    run(async {
        let b = Bench::new().await;
        let id = b.add_with("torrent Things 100 200 700", |request| request.start_paused = true).await;
        assert_eq!(b.engine.select_files(id, vec![1, 0]).await.unwrap().total, Some(300));
        assert!(b.engine.select_files(id, vec![]).await.is_err());
        assert!(b.engine.select_files(id, vec![3]).await.is_err());
        b.engine.resume(id).await.unwrap();
        let run = b.run(1).await;
        assert_eq!(run.place.selected, Some(vec![0, 1]));
        b.engine.select_files(id, vec![0]).await.unwrap();
        assert_eq!(*run.selected.lock().unwrap(), Some(vec![0]));
        run.complete();
        b.state(id, DownloadState::Seeding).await;
        // More of a complete one waits for its turn like everything else.
        let info = b.engine.select_files(id, vec![0, 2]).await.unwrap();
        assert!(info.state.is_active() || info.state == DownloadState::Queued, "{info:#?}");
        let run = b.run(2).await;
        assert!(!run.only_seed);
        run.complete();
        b.state(id, DownloadState::Seeding).await;
        assert_eq!(b.engine.pause(id).await.unwrap().state, DownloadState::Completed);
        assert_eq!(b.engine.select_files(id, vec![2]).await.unwrap().state, DownloadState::Completed);
        b.engine.select_files(id, vec![1]).await.unwrap();
        b.run(3).await;
        let page = b.server.file("/a.bin", 10);
        let http = b.engine.add(AddRequest::new(page.url())).await.unwrap().id;
        assert!(b.engine.select_files(http, vec![0]).await.is_err());
    });
}

#[test]
fn names_are_reserved_and_removal_is_left_to_the_client() {
    run(async {
        let b = Bench::new().await;
        fs::create_dir_all(b.downloads().join("My.Things.v1.2")).unwrap();
        fs::write(b.downloads().join("one.bin"), "mine").unwrap();
        let folder = b.add("torrent My.Things.v1.2 10 20").await;
        let file = b.add("torrent one.bin 10").await;
        b.run(2).await;
        assert_eq!(b.engine.get(folder).unwrap().filename, "My.Things.v1.2 (1)");
        assert_eq!(b.engine.get(file).unwrap().filename, "one (1).bin");
        assert!(b.downloads().join("one (1).bin.part").exists());
        b.engine.remove(folder, false).await.unwrap();
        b.engine.cancel(file).await.unwrap();
        let expected = [("My.Things.v1.2 (1)".to_owned(), false), ("one (1).bin".to_owned(), true)];
        assert_eq!(*b.fake.deleted.lock().unwrap(), expected);
        assert_eq!(files_in(&b.downloads()), ["My.Things.v1.2", "one.bin"]);
        b.engine.remove(file, true).await.unwrap();
        assert_eq!(b.fake.deleted.lock().unwrap().len(), 2, "nothing is left to delete");
        assert!(files_in(&b.root.join("state/downloads")).is_empty());
    });
}

#[test]
fn hostile_names_do_not_leave_the_folder() {
    run(async {
        let b = Bench::new().await;
        let id = b.add("torrent ../../evil 10 20").await;
        b.run(1).await;
        assert_eq!(b.engine.get(id).unwrap().path(), b.downloads().join("evil"));
    });
}

#[test]
fn priorities_count_for_both_kinds() {
    run(async {
        let b = Bench::new().await;
        b.engine.update_settings(patch(|p| p.max_concurrent = Some(1))).await.unwrap();
        let torrent = b.add_with("torrent Things 1000", |request| request.priority = Priority::Low).await;
        let run = b.run(1).await;
        let file = b.server.mount("/a.bin", Resource::new(Content::new(1, 3 * MB)).throttle(MB));
        let request = AddRequest { priority: Priority::High, ..AddRequest::new(file.url()) };
        let http = b.engine.add(request).await.unwrap().id;
        b.state(http, DownloadState::Downloading).await;
        assert!(run.is_over());
        assert_eq!(b.engine.get(torrent).unwrap().state, DownloadState::Queued);
        b.engine.update_settings(patch(|p| p.max_concurrent = Some(2))).await.unwrap();
        let run = b.run(2).await;
        eventually("fewer sources", || run.max_sources.load(Ordering::Relaxed) == 2).await;
        completed(&b.engine, http).await;
        eventually("all sources", || run.max_sources.load(Ordering::Relaxed) == u32::MAX).await;
    });
}

#[test]
fn whoever_makes_way_keeps_the_place_in_the_queue() {
    run(async {
        let b = Bench::new().await;
        b.engine.update_settings(patch(|p| p.max_concurrent = Some(1))).await.unwrap();
        let first = b.add("torrent First 1000").await;
        b.state(first, DownloadState::Downloading).await;
        let second = b.add("torrent Second 1000").await;
        let file = b.server.file("/a.bin", MB);
        let request = AddRequest { priority: Priority::High, ..AddRequest::new(file.url()) };
        let high = b.engine.add(request).await.unwrap().id;
        completed(&b.engine, high).await;
        b.state(first, DownloadState::Downloading).await;
        assert_eq!(b.engine.get(second).unwrap().state, DownloadState::Queued);
    });
}

#[test]
fn a_lost_torrent_file_is_said_so() {
    run(async {
        let mut b = Bench::new().await;
        let id = b.add_with("torrent Things 10", |request| request.start_paused = true).await;
        fs::remove_file(b.root.join(format!("state/downloads/{id}.torrent"))).unwrap();
        b.reopen().await;
        b.engine.resume(id).await.unwrap();
        let info = b.state(id, DownloadState::Failed).await;
        assert_eq!(info.error.as_deref(), Some("the torrent file is gone, add it once more"));
    });
}

#[test]
fn a_limit_is_shared_with_other_downloads() {
    run_timed(async || {
        let b = Bench::new().await;
        b.engine.update_settings(patch(|p| p.speed_limit = Some(2 * MB))).await.unwrap();
        let id = b.add_with("torrent Things 100000000", |request| request.priority = Priority::Low).await;
        let run = b.run(1).await;
        run.numbers.lock().unwrap().sources = 1;
        let sender = tokio::spawn({
            let run = run.clone();
            async move {
                while !run.is_over() {
                    run.receive(16_384).await
                }
            }
        });
        let file = b.server.file("/a.bin", 60 * MB);
        let http = b.engine.add(AddRequest::new(file.url())).await.unwrap().id;
        sleep(Duration::from_millis(3500)).await;
        let (before, start) = (run.traffic.received(), b.engine.get(http).unwrap().downloaded);
        sleep(Duration::from_secs(3)).await;
        let (low, normal) = (run.traffic.received() - before, b.engine.get(http).unwrap().downloaded - start);
        let ratio = normal as f64 / low as f64;
        assert!((2.5..6.0).contains(&ratio), "{normal} against {low}");
        assert!((low + normal) as f64 / 3.0 < 2.3 * MB as f64);
        b.engine.set_speed_limit(id, 50_000).await.unwrap();
        sleep(Duration::from_millis(300)).await;
        let before = run.traffic.received();
        sleep(Duration::from_secs(2)).await;
        assert!(run.traffic.received() - before < 150_000, "a limit of its own works at once");
        b.engine.pause_all().await.unwrap();
        sender.await.unwrap();
    });
}

#[test]
fn torrents_are_not_handed_over() {
    run(async {
        let b = Bench::new().await;
        let id = b.add("torrent Things 1000").await;
        b.state(id, DownloadState::Downloading).await;
        assert!(b.engine.hand_over(MB).await.is_empty());
        assert_eq!(b.engine.get(id).unwrap().state, DownloadState::Downloading);
    });
}

#[test]
fn an_engine_without_a_client_says_so() {
    run(async {
        let f = Fixture::new().await;
        let error = f.engine.add(AddRequest::new("magnet:?x")).await.unwrap_err();
        assert_eq!(error.to_string(), "this version cannot download torrents");
        // Then it is a file like any other.
        let file = f.server.mount("/a.torrent", torrent_file("torrent One 10"));
        let id = f.add(file.url()).await;
        f.completed(id).await;
        assert_eq!(f.files(), ["a.torrent"]);
    });
}

fn nights() -> TimeWindow {
    TimeWindow { is_on: true, ..TimeWindow::default() }
}

#[test]
fn seeding_has_its_hours_too() {
    run(async {
        let watch = Watch::at(MONDAY + 2 * HOUR);
        let mut b = Bench::at(watch.clone()).await;
        let settings = patch(|p| (p.download_hours, p.seed_ratio) = (Some(nights()), Some(1000)));
        b.engine.update_settings(settings).await.unwrap();
        let id = b.add("torrent Things 100 200").await;
        let first = b.run(1).await;
        first.complete();
        b.state(id, DownloadState::Seeding).await;
        watch.set(MONDAY + 8 * HOUR);
        eventually("the pause", || first.is_over()).await;
        eventually("the end", || !b.engine.is_running()).await;
        assert_eq!(b.engine.get(id).unwrap().state, DownloadState::Seeding);
        assert!(b.engine.is_busy());
        b.reopen().await;
        sleep(Duration::from_millis(100)).await;
        assert_eq!(b.fake.runs.lock().unwrap().len(), 1);
        watch.set(MONDAY + 26 * HOUR);
        let second = b.run(2).await;
        assert!(second.only_seed);
        b.state(id, DownloadState::Seeding).await;
    });
}

/// The user wanted the files at once, but others can wait for the night.
#[test]
fn whoever_resumes_a_torrent_does_not_seed_by_day() {
    run(async {
        let watch = Watch::at(MONDAY + 12 * HOUR);
        let b = Bench::at(watch.clone()).await;
        let settings = patch(|p| (p.download_hours, p.seed_ratio) = (Some(nights()), Some(1000)));
        b.engine.update_settings(settings).await.unwrap();
        let id = b.add("torrent Things 100").await;
        assert_eq!(b.engine.get(id).unwrap().text.status, "Waits until 01:00");
        b.engine.resume(id).await.unwrap();
        let run = b.run(1).await;
        sleep(Duration::from_millis(100)).await;
        assert!(!run.is_over());
        run.complete();
        eventually("the pause", || run.is_over()).await;
        assert_eq!(b.engine.get(id).unwrap().state, DownloadState::Seeding);
    });
}

/// Sending may take for ever, and goes on with the next start.
#[test]
fn seeding_is_no_reason_to_stay_awake_all_night() {
    run(async {
        let b = Bench::new().await;
        b.engine.update_settings(patch(|p| p.seed_ratio = Some(1000))).await.unwrap();
        let id = b.add("torrent Things 100").await;
        b.engine.set_when_done(WhenDone::ShutDown);
        let run = b.run(1).await;
        assert_eq!(b.engine.status().when_done_at, None);
        run.complete();
        b.state(id, DownloadState::Seeding).await;
        assert!(b.engine.status().when_done_at.is_some() && b.engine.is_running());
    });
}

#[test]
fn categories_of_torrents() {
    run(async {
        let b = Bench::new().await;
        b.engine.update_settings(patch(|p| p.sort_into_folders = Some(true))).await.unwrap();
        let film = b.add("torrent Film.mkv 100").await;
        b.run(1).await;
        let info = b.engine.get(film).unwrap();
        assert_eq!((info.category.as_deref(), info.directory), (Some("video"), b.downloads().join("Videos")));
        assert_eq!(files_in(&b.downloads().join("Videos")), ["Film.mkv.part"]);
        // Only looks like a file.
        let folder = b.add("torrent Folder.mkv 100 200").await;
        b.run(2).await;
        let info = b.engine.get(folder).unwrap();
        assert_eq!((info.category, info.directory), (None, b.downloads()));
        // The name of a magnet link is a guess.
        *b.fake.behind.lock().unwrap() = Some("torrent Song.mp3 100".into());
        let song = b.engine.add(AddRequest::new("magnet:?Song.mp3")).await.unwrap().id;
        b.run(3).await;
        let info = b.engine.get(song).unwrap();
        assert_eq!((info.category.as_deref(), info.directory), (Some("music"), b.downloads().join("Music")));
        *b.fake.behind.lock().unwrap() = Some("torrent Songs.zip 100 100".into());
        let songs = b.engine.add(AddRequest::new("magnet:?Songs.zip")).await.unwrap().id;
        b.run(4).await;
        let is_moved = |info: &DownloadInfo| info.category.is_none() && info.directory == b.downloads();
        wait_on(&b.engine, songs, "the folder of the real name", is_moved).await;
    });
}

#[test]
fn archives_are_unpacked_and_still_sent() {
    run(async {
        let b = Bench::new().await;
        let settings =
            patch(|p| (p.unpack, p.delete_unpacked, p.seed_ratio) = (Some(true), Some(true), Some(1000)));
        b.engine.update_settings(settings).await.unwrap();
        let archive = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ldm-archive/tests/data/info-zip.zip");
        let id = b.add("torrent Photos.zip 2410").await;
        let run = b.run(1).await;
        fs::copy(archive, b.downloads().join("Photos.zip")).unwrap();
        run.complete();
        let info = wait_on(&b.engine, id, "the content", |info| info.unpacked.is_some()).await;
        assert_eq!((info.state, info.unpacked), (DownloadState::Seeding, Some(b.downloads().join("Photos"))));
        assert!(b.downloads().join("Photos.zip").exists() && b.downloads().join("Photos/a.txt").exists());
        assert!(!run.is_over());
        b.engine.pause(id).await.unwrap();
        assert_eq!(b.engine.unpack(id).await.unwrap().state, DownloadState::Processing);
        wait_on(&b.engine, id, "the end", |info| info.state == DownloadState::Completed).await;
        assert!(b.downloads().join("Photos.zip").exists(), "a torrent may need it again");

        let folder = b.add("torrent Many.zip 1 2").await;
        b.run(2).await.complete();
        b.state(folder, DownloadState::Seeding).await;
        assert!(b.engine.unpack(folder).await.is_err());
    });
}

#[test]
fn folders_get_other_names_and_places() {
    run(async {
        let b = Bench::new().await;
        renames_and_moves(&b).await;
    });
}

#[cfg(all(target_os = "linux", target_pointer_width = "64", target_endian = "little"))]
#[test]
fn folders_move_on_drives_that_can_only_replace() {
    use_simple_renaming_only();
    run(async {
        let b = Bench::new().await;
        renames_and_moves(&b).await;
    });
}

async fn renames_and_moves(b: &Bench) {
    b.engine.update_settings(patch(|p| p.seed_ratio = Some(0))).await.unwrap();
    let id = b.add("torrent Things 100 200").await;
    let run = b.run(1).await;
    fs::write(b.downloads().join("Things/0.bin"), "x").unwrap();
    run.complete();
    b.state(id, DownloadState::Completed).await;
    fs::create_dir(b.downloads().join("Other")).unwrap();
    fs::write(b.downloads().join("Other/mine"), "mine").unwrap();
    let info = b.engine.relocate(id, Some("Other".into()), None).await.unwrap();
    assert_eq!(info.filename, "Other (1)");
    let folder = b.root.join("elsewhere");
    let info = b.engine.relocate(id, None, Some(folder.clone())).await.unwrap();
    assert_eq!(info.path(), folder.join("Other (1)"));
    assert_eq!(fs::read(info.path().join("0.bin")).unwrap(), b"x");
    assert_eq!(files_in(&b.downloads()), ["Other"]);
    assert_eq!(files_in(&b.downloads().join("Other")), ["mine"]);
}
