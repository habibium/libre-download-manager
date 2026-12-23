//! Torrents through the real `ldmd`, from users on this computer.

mod support;
#[path = "../../ldm-torrent/tests/swarm/support.rs"]
#[allow(dead_code)]
mod swarm;

use std::thread;
use std::time::{Duration, Instant};

use ldm_ipc::protocol::*;
use ldm_ipc::types::{AddRequest, DownloadId, DownloadInfo, DownloadState, Kind, SettingsPatch};
use ldm_ipc::{Client, Error};
use ldm_testserver::torrent::{TestTorrent, Tracker};
use ldm_testserver::{Body, Content, Resource, TestServer};
use support::{Daemon, Home, call, wait};
use swarm::User;

const MB: u64 = 1_000_000;

/// Somebody who has all of a torrent, and a tracker that knows him.
struct Offer {
    torrent: TestTorrent,
    tracker: Tracker,
    seed: User,
    _runtime: tokio::runtime::Runtime,
}

impl Offer {
    fn new(torrent: TestTorrent) -> Self {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let (torrent, tracker, seed) = runtime.block_on(async {
            let tracker = Tracker::start().await;
            let torrent = torrent.tracker(tracker.http());
            let seed = User::seed(&torrent).started();
            seed.complete().await;
            seed.wait("the tracker", |_| !tracker.announces().is_empty()).await;
            (torrent, tracker, seed)
        });
        Self { torrent, tracker, seed, _runtime: runtime }
    }
}

/// Without a way to the public.
fn start(home: &Home, arguments: &[&str]) -> Daemon {
    home.start_with_env(arguments, &[("LDM_TORRENT_NODES", "")])
}

fn add(client: &mut Client, torrent: &TestTorrent) -> DownloadId {
    call::<Add>(client, AddRequest { torrent: Some(torrent.base64()), ..AddRequest::default() }).id
}

fn seeding(client: &mut Client, id: DownloadId) -> DownloadInfo {
    wait(client, id, "all of it", |info| info.state == DownloadState::Seeding)
}

fn settings(client: &mut Client, change: impl FnOnce(&mut SettingsPatch)) {
    let mut patch = SettingsPatch::default();
    change(&mut patch);
    call::<UpdateSettings>(client, patch);
}

#[test]
fn a_look_a_choice_and_a_download() {
    let files = [
        ("a.bin", Content::new(1, 3 * MB)),
        ("b.bin", Content::new(2, 2 * MB)),
        ("c.bin", Content::new(3, MB)),
    ];
    let offer = Offer::new(TestTorrent::folder("Things", &files));
    let home = Home::new();
    let daemon = start(&home, &[]);
    let mut client = daemon.client();
    let link = offer.torrent.magnet(&[offer.seed.address()]);
    let preview =
        call::<InspectTorrent>(&mut client, InspectParams { url: Some(link.clone()), torrent: None });
    assert_eq!((preview.name.as_str(), preview.total), ("Things", 6 * MB));
    let indexes: Vec<u32> = preview.files.iter().map(|file| file.index).collect();
    assert_eq!(indexes, [0, 1, 2]);

    let request = AddRequest { files: Some(vec![1]), ..AddRequest::new(link) };
    let info = call::<Add>(&mut client, request);
    assert_eq!((info.kind, info.total), (Kind::Torrent, Some(2 * MB)));
    seeding(&mut client, info.id);
    call::<SelectFiles>(&mut client, SelectFilesParams { id: info.id, files: vec![1, 2] });
    let info = wait(&mut client, info.id, "more", |info| info.downloaded == 3 * MB && info.state.has_file());
    assert_eq!(info.path(), home.downloads().join("Things"));
    let details = call::<Details>(&mut client, Id { id: info.id }).torrent.unwrap();
    let there: Vec<_> = details.files.iter().map(|file| (file.selected, file.downloaded)).collect();
    assert_eq!(there, [(false, 0), (true, 2 * MB), (true, MB)]);
    let error = client.call::<SelectFiles>(SelectFilesParams { id: info.id, files: vec![3] }).unwrap_err();
    assert!(error.to_string().contains("no file 3"), "{error}");
    call::<RemoveDownload>(&mut client, Remove { id: info.id, delete_file: true });
    assert!(support::files_in(&home.downloads()).is_empty());
}

#[test]
fn a_killed_engine_continues() {
    let offer = Offer::new(TestTorrent::file("big.bin", Content::new(1, 60 * MB)).piece_length(256 * 1024));
    let home = Home::new();
    let mut daemon = start(&home, &[]);
    settings(&mut daemon.client(), |patch| patch.speed_limit = Some(12 * MB));
    let id = add(&mut daemon.client(), &offer.torrent);
    for goal in [15 * MB, 35 * MB] {
        wait(&mut daemon.client(), id, "progress", |info| info.downloaded > goal);
        daemon.kill();
        daemon = start(&home, &[]);
        // Saved every two seconds or so.
        let now = call::<Get>(&mut daemon.client(), Id { id }).downloaded;
        wait(&mut daemon.client(), id, "the older progress", |info| {
            info.downloaded + 40 * MB > goal.max(now)
        });
    }
    settings(&mut daemon.client(), |patch| patch.speed_limit = Some(0));
    seeding(&mut daemon.client(), id);
    offer.torrent.assert_files(&home.downloads());
    assert!(offer.seed.traffic.sent() < 130 * MB, "{} bytes for 60 MB", offer.seed.traffic.sent());
}

#[test]
fn hanging_up_ends_the_search() {
    let offer = Offer::new(TestTorrent::file("a.bin", Content::new(1, MB)));
    let unknown = TestTorrent::file("nobody.bin", Content::new(9, MB)).tracker(offer.tracker.http());
    let home = Home::new();
    let daemon = start(&home, &["--idle-exit", "2"]);
    let mut raw = daemon.raw();
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "torrent.inspect", "params": { "url": unknown.magnet(&[]) }
    });
    raw.send(format!("{request}\n").as_bytes()).unwrap();
    let hash = unknown.info_hash().to_vec();
    let asked = || offer.tracker.announces().iter().filter(|announce| announce.info_hash == hash).count();
    support::eventually("the search", || asked() == 1);
    drop(raw);
    // An engine that still searched would not count as idle, or would take the time that this may last.
    let start = Instant::now();
    assert!(daemon.wait().success());
    assert!(start.elapsed() < Duration::from_secs(8));
}

/// A browser that asks for the torrent behind `url`.
fn ask_like_a_browser(daemon: &Daemon, url: &str) -> support::Raw {
    let mut raw = daemon.raw();
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "download.add", "params": { "url": url, "verify": true }
    });
    raw.send(format!("{request}\n").as_bytes()).unwrap();
    raw
}

#[test]
fn a_browser_that_gives_up_leaves_a_known_torrent_alone() {
    let offer = Offer::new(TestTorrent::file("a.bin", Content::new(1, MB)));
    let server = TestServer::start_blocking();
    let mut resource = Resource::new(Content::new(1, 1)).delay(Duration::from_millis(700));
    resource.body = Body::Bytes(offer.torrent.content().into());
    let file = server.mount("/a.torrent", resource);
    for is_known_before in [true, false] {
        let home = Home::new();
        let daemon = start(&home, &[]);
        if is_known_before {
            let id = add(&mut daemon.client(), &offer.torrent);
            seeding(&mut daemon.client(), id);
        }
        let asked = file.hits().len();
        let browser = ask_like_a_browser(&daemon, &file.url());
        support::eventually("the request", || file.hits().len() > asked);
        let id = add(&mut daemon.client(), &offer.torrent);
        drop(browser);
        thread::sleep(Duration::from_millis(1400));
        assert_eq!(call::<List>(&mut daemon.client(), Empty {}).len(), 1);
        seeding(&mut daemon.client(), id);
        offer.torrent.assert_files(&home.downloads());
    }
}

#[test]
fn a_browser_that_gives_up_leaves_no_new_torrent() {
    let offer = Offer::new(TestTorrent::file("a.bin", Content::new(1, MB)));
    let server = TestServer::start_blocking();
    let mut resource = Resource::new(Content::new(1, 1)).delay(Duration::from_millis(500));
    resource.body = Body::Bytes(offer.torrent.content().into());
    let file = server.mount("/a.torrent", resource);
    let home = Home::new();
    let daemon = start(&home, &[]);
    let browser = ask_like_a_browser(&daemon, &file.url());
    support::eventually("the request", || !file.hits().is_empty());
    drop(browser);
    thread::sleep(Duration::from_millis(1200));
    assert!(call::<List>(&mut daemon.client(), Empty {}).is_empty());
    assert!(support::files_in(&home.downloads()).is_empty());
}

#[test]
fn an_engine_with_nothing_left_to_send_exits() {
    let offer = Offer::new(TestTorrent::file("a.bin", Content::new(1, MB)));
    let home = Home::new();
    let daemon = start(&home, &["--idle-exit", "1"]);
    let id = add(&mut daemon.client(), &offer.torrent);
    seeding(&mut daemon.client(), id);
    thread::sleep(Duration::from_millis(2500));
    let mut daemon = daemon;
    daemon.assert_alive();
    let paused = call::<Pause>(&mut daemon.client(), Id { id });
    assert_eq!(paused.state, DownloadState::Completed);
    assert!(daemon.wait().success());
    offer.torrent.assert_files(&home.downloads());
}

#[test]
fn torrents_need_little_memory() {
    let offer = Offer::new(TestTorrent::file("big.bin", Content::new(1, 300 * MB)).piece_length(1 << 20));
    let home = Home::new();
    let daemon = start(&home, &[]);
    let mut client = daemon.client();
    let before = daemon.memory_kb();
    let id = add(&mut client, &offer.torrent);
    let most = std::cell::Cell::new(0);
    wait(&mut client, id, "all of it", |info| {
        most.set(daemon.memory_kb().max(most.get()));
        info.state == DownloadState::Seeding
    });
    let most = most.get();
    println!("{before} kB before, {most} kB at most, {} kB while seeding", daemon.memory_kb());
    assert!(most < before + 60_000, "{before} kB before, {most} kB at most");
    call::<Pause>(&mut client, Id { id });
}

#[test]
fn what_cannot_work_is_said_plainly() {
    let home = Home::new();
    let daemon = start(&home, &[]);
    let mut client = daemon.client();
    for (request, expected) in [
        (AddRequest::new("magnet:?xt=urn:sha1:x"), "does not belong to a torrent"),
        (AddRequest::new("magnet:?xt=urn:btmh:1220aa"), "version 2"),
        (
            AddRequest { torrent: Some("bm9uc2Vuc2U=".into()), ..AddRequest::default() },
            "not a valid torrent file",
        ),
        (AddRequest { torrent: Some("%".into()), ..AddRequest::default() }, "not valid Base64"),
    ] {
        match client.call::<Add>(request) {
            Err(Error::Rpc(error)) => {
                assert_eq!(error.code, error_code::INVALID);
                assert!(error.message.contains(expected), "{}", error.message);
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(call::<List>(&mut client, Empty {}).is_empty());
}
