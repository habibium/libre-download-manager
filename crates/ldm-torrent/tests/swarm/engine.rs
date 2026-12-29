//! The engine and the client together.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ldm_engine::types::{
    AddRequest, DownloadId, DownloadInfo, DownloadState, Priority, ProxyMode, ProxySettings, SettingsPatch,
};
use ldm_engine::{Engine, EngineConfig, HttpTransport, TorrentPatience};
use ldm_testserver::torrent::{TestTorrent, Tracker};
use ldm_testserver::{Content, ProxyOptions, ProxyServer, Resource, TestServer};
use ldm_torrent::Client;
use tempfile::TempDir;
use tokio::time::{sleep, timeout};

use crate::support::*;

struct Bench {
    engine: Engine,
    folder: TempDir,
}

fn open(folder: &Path) -> impl Future<Output = Engine> + use<> {
    let mut config = EngineConfig::new(folder.join("state"), folder.join("downloads"));
    config.torrents = Some(Arc::new(Client::new(quiet())));
    config.torrent_patience =
        TorrentPatience { download: Duration::from_secs(1), seeding: Duration::from_secs(2) };
    async { Engine::open(config).await.unwrap() }
}

impl Bench {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        Self { engine: open(folder.path()).await, folder }
    }

    async fn settings(&self, change: impl FnOnce(&mut SettingsPatch)) {
        let mut patch = SettingsPatch::default();
        change(&mut patch);
        self.engine.update_settings(patch).await.unwrap();
    }

    async fn add(&self, torrent: &TestTorrent) -> DownloadId {
        self.add_with(torrent, |_| {}).await
    }

    async fn add_with(&self, torrent: &TestTorrent, change: impl FnOnce(&mut AddRequest)) -> DownloadId {
        let mut request = AddRequest { torrent: Some(torrent.base64()), ..AddRequest::default() };
        change(&mut request);
        self.engine.add(request).await.unwrap().id
    }

    async fn wait(
        &self,
        id: DownloadId,
        what: &str,
        condition: impl Fn(&DownloadInfo) -> bool,
    ) -> DownloadInfo {
        let start = Instant::now();
        loop {
            let info = self.engine.get(id).unwrap();
            if condition(&info) {
                return info;
            }
            assert!(start.elapsed() < Duration::from_secs(25), "waited in vain for {what}: {info:#?}");
            sleep(Duration::from_millis(10)).await;
        }
    }

    async fn state(&self, id: DownloadId, state: DownloadState) -> DownloadInfo {
        self.wait(id, &format!("{state:?}"), |info| info.state == state).await
    }

    fn downloads(&self) -> PathBuf {
        self.folder.path().join("downloads")
    }

    fn files(&self) -> Vec<String> {
        files_below(&self.downloads())
    }
}

/// A torrent with a tracker, and somebody who has all of it.
async fn offered(torrent: TestTorrent) -> (TestTorrent, Tracker, User) {
    let tracker = Tracker::start().await;
    let torrent = torrent.tracker(tracker.http());
    let seed = User::seed(&torrent).started();
    seed.complete().await;
    seed.wait("the tracker", |_| !tracker.announces().is_empty()).await;
    (torrent, tracker, seed)
}

fn folder() -> TestTorrent {
    TestTorrent::folder(
        "Things",
        &[
            ("a.bin", Content::new(1, 3 * MB)),
            ("sub/b.bin", Content::new(2, 2 * MB + 5)),
            ("c.txt", Content::new(3, 9)),
        ],
    )
}

#[test]
fn from_the_list_to_the_disk() {
    run(async {
        let (torrent, _tracker, seed) = offered(folder()).await;
        let b = Bench::new().await;
        let id = b.add(&torrent).await;
        let info = b.state(id, DownloadState::Seeding).await;
        torrent.assert_files(&b.downloads());
        assert_eq!((info.downloaded, info.total), (torrent.size(), Some(torrent.size())));
        assert!(info.verified);
        let details = b.engine.details(id).unwrap().torrent.unwrap();
        assert!(details.files.iter().all(|file| file.selected && file.downloaded == file.size));
        // Nobody else wants it.
        b.state(id, DownloadState::Completed).await;
        assert_eq!(seed.traffic.sent(), torrent.size());
        b.engine.remove(id, true).await.unwrap();
        assert!(b.files().is_empty());
    });
}

/// Its name only exists behind the proxy. Nobody knows where it is, so it cannot send anybody to this
/// computer, on which the other user is.
#[test]
fn a_tracker_behind_a_proxy() {
    run(async {
        let tracker = Tracker::start().await;
        let at = tracker.http().split('/').nth(2).unwrap().parse().unwrap();
        let torrent = folder().tracker("http://tracker.test/announce");
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        tracker.add_peer(&torrent, seed.address());
        for (is_socks, scheme) in [(false, "http"), (true, "socks5h")] {
            let mut options = ProxyOptions { is_socks, ..ProxyOptions::default() };
            options.hosts.insert("tracker.test:80".into(), at);
            let proxy = ProxyServer::start(options);
            let url = format!("{scheme}://127.0.0.1:{}", proxy.port());
            let b = Bench::new().await;
            let proxied = ProxySettings { mode: ProxyMode::Manual, url, bypass: Vec::new() };
            b.settings(|s| s.proxy = Some(proxied)).await;
            let before = tracker.announces().len();
            let id = b.add(&torrent).await;
            b.wait(id, "the tracker", |_| tracker.announces().len() > before).await;
            sleep(Duration::from_millis(300)).await;
            assert!(proxy.asked().iter().all(|one| one.contains("tracker.test")), "{:?}", proxy.asked());
            assert_eq!((b.engine.get(id).unwrap().connections, seed.traffic.sent()), (0, 0));
        }
    });
}

#[test]
fn torrents_get_other_names_and_folders() {
    run(async {
        let big = Content::new(1, 12 * MB);
        for (torrent, extension, file, content) in [
            (folder(), "", "Last/a.bin", Content::new(1, 3 * MB)),
            (TestTorrent::file("big.bin", big), ".bin", "Last.bin", big),
        ] {
            let (torrent, _tracker, seed) = offered(torrent).await;
            let b = Bench::new().await;
            let request =
                AddRequest { torrent: Some(torrent.base64()), speed_limit: MB, ..AddRequest::default() };
            let id = b.engine.add(request).await.unwrap().id;
            b.wait(id, "progress", |info| info.downloaded > MB).await;
            // While it is loaded, and once more without that.
            let new = b.folder.path().join("new");
            let info = b.engine.relocate(id, Some("Other".into()), Some(new.clone())).await.unwrap();
            assert!(info.state.is_active() && info.directory == new, "{info:#?}");
            assert!(b.files().is_empty(), "{:?}", b.files());
            b.wait(id, "the older progress", |info| info.downloaded > MB).await;
            b.engine.pause(id).await.unwrap();
            let info = b.engine.relocate(id, Some("Third".into()), None).await.unwrap();
            assert_eq!((info.filename, info.state), (format!("Third{extension}"), DownloadState::Paused));
            b.engine.set_speed_limit(id, 0).await.unwrap();
            b.engine.resume(id).await.unwrap();
            b.state(id, DownloadState::Seeding).await;
            // Nothing was fetched twice, except for what was on its way.
            assert!(seed.traffic.sent() < torrent.size() + 3 * MB, "{} bytes", seed.traffic.sent());
            let info = b.engine.relocate(id, Some("Last".into()), Some(b.downloads())).await.unwrap();
            assert_eq!(info.state, DownloadState::Seeding);
            content.assert_file(&b.downloads().join(file));
            assert!(files_below(&new).is_empty());
            b.engine.remove(id, true).await.unwrap();
            assert!(b.files().is_empty(), "{:?}", b.files());
        }
    });
}

#[test]
fn a_restart_and_a_crash() {
    run(async {
        let torrent = TestTorrent::file("big.bin", Content::new(1, 60 * MB)).piece_length(256 * 1024);
        let (torrent, _tracker, _seed) = offered(torrent).await;
        let folder = tempfile::tempdir().unwrap();
        // On a runtime of its own, which can end like a killed process.
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let request =
            AddRequest { torrent: Some(torrent.base64()), speed_limit: 10 * MB, ..AddRequest::default() };
        let opening = open(folder.path());
        let (engine, id) = runtime
            .spawn(async move {
                let engine = opening.await;
                let id = engine.add(request).await.unwrap().id;
                (engine, id)
            })
            .await
            .unwrap();
        let start = Instant::now();
        while engine.get(id).unwrap().downloaded < 30 * MB {
            assert!(start.elapsed() < Duration::from_secs(20), "{:?}", engine.get(id));
            sleep(Duration::from_millis(20)).await;
        }
        tokio::task::spawn_blocking(move || runtime.shutdown_timeout(Duration::from_secs(1))).await.unwrap();
        drop(engine);

        let b = Bench { engine: open(folder.path()).await, folder };
        let saved = b.engine.get(id).unwrap();
        assert!(saved.state.is_active(), "{saved:#?}");
        b.wait(id, "the older progress", |info| info.downloaded > 5 * MB).await;
        b.engine.pause(id).await.unwrap();
        b.engine.shutdown().await;
        let before = b.engine.get(id).unwrap().downloaded;
        let b = Bench { engine: open(b.folder.path()).await, folder: b.folder };
        assert_eq!(b.engine.get(id).unwrap().downloaded, before);
        assert_eq!(b.engine.get(id).unwrap().state, DownloadState::Paused);
        b.engine.set_speed_limit(id, 0).await.unwrap();
        b.engine.resume(id).await.unwrap();
        b.state(id, DownloadState::Seeding).await;
        torrent.assert_files(&b.downloads());
    });
}

/// Neither the torrent nor anybody else tells where its user is.
#[test]
fn lists_of_trackers() {
    run(async {
        let (server, tracker) = (TestServer::start().await, Tracker::start().await);
        let list = format!("udp://nobody.invalid:1/announce\n\n{}\n", tracker.http());
        let list = server.mount("/trackers.txt", Resource::html(list).content_type("text/plain"));
        let torrent = folder();
        let seed = User::seed(&torrent);
        seed.trackers.send_replace(Arc::new([tracker.udp()]));
        let _seed = seed.started();

        let b = Bench::new().await;
        b.settings(|s| s.tracker_lists = Some(vec![list.url()])).await;
        let id = b.add(&torrent).await;
        sleep(Duration::from_millis(500)).await;
        assert!(list.hits().is_empty(), "nobody has asked for it");
        // While it is running.
        b.settings(|s| s.extra_trackers = Some(true)).await;
        b.state(id, DownloadState::Seeding).await;
        torrent.assert_files(&b.downloads());

        // A private one stays among its own.
        let private = TestTorrent::file("private.bin", Content::new(9, MB)).private();
        let id = b.add(&private).await;
        b.state(id, DownloadState::Retrying).await;
        // The other one may only now tell that it is complete.
        assert!(tracker.announces().iter().all(|announce| announce.info_hash != private.info_hash()));
        assert_eq!(list.hits().len(), 1);
        b.engine.shutdown().await;

        // The next engine knows them already.
        let engine = open(b.folder.path()).await;
        let id = engine.add(AddRequest { torrent: Some(torrent.base64()), ..AddRequest::default() }).await;
        engine.resume(id.unwrap().id).await.unwrap_err();
        sleep(Duration::from_millis(500)).await;
        assert_eq!(list.hits().len(), 1);
    });
}

#[test]
fn private_torrents_only_use_their_tracker() {
    run(async {
        let (torrent, tracker, _seed) = offered(folder().private()).await;
        let b = Bench::new().await;
        let id = b.add(&torrent).await;
        b.state(id, DownloadState::Seeding).await;
        torrent.assert_files(&b.downloads());
        assert!(b.engine.details(id).unwrap().torrent.unwrap().is_private);
        assert!(!b.folder.path().join("state/dht.nodes").exists());
        b.engine.pause(id).await.unwrap();
        let last = tracker.announces().pop().unwrap();
        assert_eq!((last.event.as_str(), last.left, last.downloaded), ("stopped", 0, torrent.size()));
        assert!(last.user_agent.starts_with("LibreDownloadManager/"));
    });
}

#[test]
fn seeding_until_enough_was_given() {
    run(async {
        let (torrent, _tracker, seed) = offered(folder()).await;
        let b = Bench::new().await;
        b.settings(|patch| patch.seed_ratio = Some(100)).await;
        let id = b.add(&torrent).await;
        b.state(id, DownloadState::Seeding).await;
        drop(seed);
        let other = User::new(&torrent).started();
        other.complete().await;
        torrent.assert_files(other.folder.path());
        let info = b.state(id, DownloadState::Completed).await;
        assert!(info.uploaded >= torrent.size(), "{info:#?}");
        let stats = b.engine.stats().await;
        assert_eq!(stats.total_files, 1);
    });
}

#[test]
fn limits_hold_in_both_directions() {
    run(async {
        let torrent = TestTorrent::file("big.bin", Content::new(1, 30 * MB)).piece_length(256 * 1024);
        let (torrent, _tracker, seed) = offered(torrent).await;
        let b = Bench::new().await;
        b.settings(|patch| (patch.speed_limit, patch.upload_limit) = (Some(3 * MB), Some(MB))).await;
        let id = b.add(&torrent).await;
        b.wait(id, "progress", |info| info.downloaded > 0).await;
        // The share of a limited speed grows step by step.
        sleep(Duration::from_secs(3)).await;
        let (start, before) = (Instant::now(), b.engine.get(id).unwrap().downloaded);
        sleep(Duration::from_secs(3)).await;
        let speed = (b.engine.get(id).unwrap().downloaded - before) as f64 / start.elapsed().as_secs_f64();
        assert!((2.2..3.6).contains(&(speed / MB as f64)), "{speed} bytes per second");
        b.settings(|patch| patch.speed_limit = Some(0)).await;
        b.state(id, DownloadState::Seeding).await;
        drop(seed);
        let other = User::new(&torrent).started();
        other.wait("data", |user| user.traffic.received() > 0).await;
        let (start, before) = (Instant::now(), other.traffic.received());
        sleep(Duration::from_secs(3)).await;
        let speed = (other.traffic.received() - before) as f64 / start.elapsed().as_secs_f64();
        assert!((0.7..1.3).contains(&(speed / MB as f64)), "{speed} bytes per second");
    });
}

#[test]
fn priorities_next_to_other_downloads() {
    run(async {
        let torrent = TestTorrent::file("big.bin", Content::new(1, 60 * MB)).piece_length(256 * 1024);
        let (torrent, _tracker, _seed) = offered(torrent).await;
        let server = TestServer::start().await;
        let file = server.mount("/a.bin", Resource::new(Content::new(2, 60 * MB)));
        let b = Bench::new().await;
        b.settings(|patch| patch.speed_limit = Some(4 * MB)).await;
        let high = b.add_with(&torrent, |request| request.priority = Priority::High).await;
        let normal = b.engine.add(AddRequest::new(file.url())).await.unwrap().id;
        for id in [high, normal] {
            b.wait(id, "a start", |info| info.downloaded > 0).await;
        }
        sleep(Duration::from_secs(6)).await;
        let before = [high, normal].map(|id| b.engine.get(id).unwrap().downloaded);
        sleep(Duration::from_secs(4)).await;
        let after = [high, normal].map(|id| b.engine.get(id).unwrap().downloaded);
        let ratio = (after[0] - before[0]) as f64 / (after[1] - before[1]).max(1) as f64;
        assert!((2.0..7.0).contains(&ratio), "{before:?} {after:?}");
    });
}

#[test]
fn hostile_names_stay_in_the_folder() {
    run(async {
        let mut torrent = TestTorrent::folder(
            "../../escape",
            &[
                ("../../../../tmp/evil", Content::new(1, 50 * KB)),
                ("con/aux.txt", Content::new(2, 50 * KB)),
                ("same", Content::new(3, 50 * KB)),
                ("SAME", Content::new(4, 50 * KB)),
                ("a:b?.txt", Content::new(5, 50 * KB)),
            ],
        );
        torrent.files[0].path = ["..", "..", "/etc/evil"].map(String::from).to_vec();
        let tracker = Tracker::start().await;
        let torrent = torrent.tracker(tracker.http());
        // Has the same bytes where they end up after all.
        let mut seed = User::with("escape".into(), torrent.content(), quiet());
        let names = ["_/_/evil", "_con/_aux.txt", "same", "SAME (1)", "a_b_.txt"];
        for (name, file) in names.iter().zip(&torrent.files) {
            let path = seed.folder.path().join("escape").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file.content.bytes(0, file.content.size)).unwrap();
        }
        seed.start();
        seed.complete().await;
        let b = Bench::new().await;
        let id = b.add(&torrent).await;
        let info = b.state(id, DownloadState::Seeding).await;
        assert_eq!(info.path(), b.downloads().join("escape"));
        assert_eq!(
            b.files(),
            ["escape/SAME (1)", "escape/_/_/evil", "escape/_con/_aux.txt", "escape/a_b_.txt", "escape/same"]
        );
    });
}

#[test]
fn removal_takes_only_what_belongs_to_the_torrent() {
    run(async {
        let (torrent, _tracker, _seed) = offered(folder()).await;
        let b = Bench::new().await;
        let id = b.add(&torrent).await;
        b.state(id, DownloadState::Seeding).await;
        fs::write(b.downloads().join("Things/sub/mine.txt"), "mine").unwrap();
        b.engine.remove(id, true).await.unwrap();
        assert_eq!(b.files(), ["Things/sub/mine.txt"]);
        let id = b.add(&torrent).await;
        b.state(id, DownloadState::Seeding).await;
        assert_eq!(b.engine.get(id).unwrap().filename, "Things (1)");
        b.engine.remove(id, false).await.unwrap();
        assert!(b.files().contains(&"Things (1)/a.bin".to_owned()));
    });
}

#[test]
fn a_magnet_link_from_a_look_to_the_end() {
    run(async {
        let (torrent, _tracker, _seed) = offered(folder()).await;
        let b = Bench::new().await;
        let link = torrent.magnet();
        let preview = b.engine.inspect_torrent(Some(link.clone()), None).await.unwrap();
        assert_eq!(
            (preview.name.as_str(), preview.files.len(), preview.total),
            ("Things", 3, torrent.size())
        );
        let request = AddRequest { files: Some(vec![2]), ..AddRequest::new(link) };
        let id = b.engine.add(request).await.unwrap().id;
        b.state(id, DownloadState::Seeding).await;
        let info = b.engine.select_files(id, vec![1, 2]).await.unwrap();
        assert_ne!(info.state, DownloadState::Seeding);
        b.state(id, DownloadState::Seeding).await;
        b.engine.pause(id).await.unwrap();
        assert_eq!(b.files(), ["Things/c.txt", "Things/sub/b.bin"]);
        torrent.files[1].content.assert_file(&b.downloads().join("Things/sub/b.bin"));
    });
}

#[test]
fn a_folder_that_is_gone_is_said_so() {
    run(async {
        let (torrent, _tracker, _seed) = offered(folder()).await;
        let b = Bench::new().await;
        let id = b.add_with(&torrent, |request| request.speed_limit = MB).await;
        b.wait(id, "progress", |info| info.downloaded > MB).await;
        b.engine.pause(id).await.unwrap();
        fs::rename(b.downloads(), b.folder.path().join("unplugged")).unwrap();
        b.engine.resume(id).await.unwrap();
        let info = b.state(id, DownloadState::Failed).await;
        assert_eq!(info.error.as_deref(), Some("the download folder is not available"));
        fs::rename(b.folder.path().join("unplugged"), b.downloads()).unwrap();
        b.engine.set_speed_limit(id, 0).await.unwrap();
        b.engine.resume(id).await.unwrap();
        b.state(id, DownloadState::Seeding).await;
        torrent.assert_files(&b.downloads());
    });
}

/// Whoever runs a tracker, or only writes a link, must not choose what we ask services inside for.
#[test]
fn trackers_do_not_lead_into_the_own_network() {
    run(async {
        let inside = TestServer::start().await;
        let service = inside.mount("/admin/reboot", Resource::html("done"));
        let outside = TestServer::start().await;
        let announce = outside.mount("/announce", Resource::redirect(302, service.url()));
        let hosts = [("tracker.example".to_owned(), vec![([127, 0, 0, 1], outside.port()).into()])];
        let home = tempfile::tempdir().unwrap();
        let mut config = EngineConfig::new(home.path().join("state"), home.path().join("downloads"));
        config.torrents = Some(Arc::new(Client::new(quiet())));
        let transport = Arc::new(HttpTransport::with_hosts(hosts.into()));
        let engine = Engine::open_with_transport(config, transport).await.unwrap();
        let named = format!("http://tracker.example:{}", outside.port());
        for tracker in [service.url(), format!("{named}/x"), format!("{named}/announce"), announce.url()] {
            let link = folder().tracker(tracker).magnet();
            let _ = timeout(Duration::from_secs(1), engine.inspect_torrent(Some(link), None)).await;
        }
        assert_eq!((announce.hits().len(), service.hits().len()), (2, 0));
    });
}

#[test]
fn a_partial_file_of_others_next_to_a_finished_torrent_stays() {
    run(async {
        for torrent in [TestTorrent::file("movie.mkv", Content::new(1, MB)), folder()] {
            let (torrent, _tracker, _seed) = offered(torrent).await;
            let b = Bench::new().await;
            b.settings(|patch| patch.seed_ratio = Some(0)).await;
            for deletes in [false, true] {
                let id = b.add(&torrent).await;
                let info = b.state(id, DownloadState::Completed).await;
                let foreign = b.downloads().join(format!("{}.part", info.filename));
                fs::write(&foreign, b"another program is writing this").unwrap();
                match deletes {
                    true => b.engine.remove(id, true).await.unwrap(),
                    false => b.engine.clear_finished().await.unwrap(),
                }
                assert_eq!(fs::read(&foreign).unwrap(), b"another program is writing this");
            }
        }
    });
}
