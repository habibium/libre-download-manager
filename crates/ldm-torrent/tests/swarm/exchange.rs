use std::time::Duration;

use ldm_engine::types::MAP_CELLS;
use ldm_engine::{TorrentClient, TorrentPhase};
use ldm_testserver::Content;
use ldm_testserver::torrent::{TestTorrent, Tracker};
use tokio::time::sleep;

use crate::support::*;

fn mixed() -> TestTorrent {
    TestTorrent::folder(
        "Mixed",
        &[
            ("one.bin", Content::new(1, 3 * MB + 17)),
            ("sub/two.bin", Content::new(2, 5 * MB)),
            ("sub/tiny.txt", Content::new(3, 5)),
            ("empty", Content::new(4, 0)),
            ("three.bin", Content::new(5, 2 * MB + 1)),
        ],
    )
}

#[test]
fn a_complete_download() {
    run(async {
        let torrent = mixed();
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        assert_eq!(seed.phases(), [TorrentPhase::Checking, TorrentPhase::Complete]);
        let mut user = User::new(&torrent).knows(&[&seed]).started();
        user.complete().await;
        torrent.assert_files(user.folder.path());
        let numbers = user.running().numbers();
        assert_eq!((numbers.downloaded, numbers.total), (torrent.size(), torrent.size()));
        assert_eq!(user.running().insight().map, [100; MAP_CELLS]);
        assert_eq!(user.traffic.received(), torrent.size());
        user.stop().await;
        assert_eq!(
            user.files(),
            ["Mixed/empty", "Mixed/one.bin", "Mixed/sub/tiny.txt", "Mixed/sub/two.bin", "Mixed/three.bin"]
        );
        assert_eq!(user.client.describe(&user.place()).map, [100; MAP_CELLS]);
    });
}

#[test]
fn everybody_shares_what_they_have() {
    run(async {
        let torrent = TestTorrent::file("big.bin", Content::new(1, 24 * MB)).piece_length(256 * 1024);
        let tracker = Tracker::start().await;
        let torrent = torrent.tracker(tracker.http());
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        let users: Vec<User> = (0..4).map(|_| User::new(&torrent).started()).collect();
        for user in &users {
            user.complete().await;
            torrent.assert_files(user.folder.path());
        }
        let shared: u64 = users.iter().map(|user| user.traffic.sent()).sum();
        assert!(shared > 0, "nobody but the first user has sent anything");
        let events: Vec<String> = tracker.announces().into_iter().map(|announce| announce.event).collect();
        assert_eq!(events.iter().filter(|event| *event == "completed").count(), 4);
    });
}

#[test]
fn a_magnet_link_leads_to_the_same_torrent() {
    run(async {
        let torrent = mixed();
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        let mut user = User::new(&torrent);
        let tracker = Tracker::start().await;
        let link = tracker.magnet(&torrent, &[seed.address()]);
        let resolved = user.client.resolve(&link, user.network()).await;
        let facts = user.client.read(&resolved.content).unwrap();
        assert_eq!(facts.info_hash, torrent.hash_text());
        (user.content, user.peers) = (resolved.content.to_vec(), resolved.peers);
        user.start();
        user.complete().await;
        torrent.assert_files(user.folder.path());
    });
}

#[test]
fn progress_survives_a_pause_and_a_crash() {
    run(async {
        let torrent = TestTorrent::file("big.bin", Content::new(1, 40 * MB)).piece_length(128 * 1024);
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        let mut user = User::new(&torrent).knows(&[&seed]).started();
        user.progress(4 * MB).await;
        user.stop().await;
        assert_eq!(user.files(), ["big.bin.part"]);
        let before = user.client.describe(&user.place()).downloaded[0];
        assert!(before >= 4 * MB);
        // It remembers who had something.
        user.peers.clear();
        user.start();
        user.wait("more", |user| user.running().numbers().downloaded > before).await;
        assert!(!user.phases().contains(&TorrentPhase::Checking));
        // Long enough for the state to be saved.
        user.crash().await;
        user.peers.push(seed.address());
        user.start();
        user.complete().await;
        torrent.assert_files(user.folder.path());
        // What was on its way when it stopped is lost, but no more than that.
        assert!(user.traffic.received() < 40 * MB + 30 * MB, "{}", user.traffic.received());
    });
}

#[test]
fn a_full_disk_is_only_a_pause() {
    run(async {
        let torrent = TestTorrent::file("big.bin", Content::new(1, 80 * MB)).piece_length(256 * 1024);
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        let mut user = User::new(&torrent).knows(&[&seed]).started();
        user.progress(4 * MB).await;
        user.fill_disk();
        assert_eq!(user.failure().await, "the disk is full");
        // It knows by itself whom to ask, and does not begin anew.
        user.peers.clear();
        user.start();
        assert!(user.running().numbers().downloaded >= 4 * MB);
        user.complete().await;
        torrent.assert_files(user.folder.path());
    });
}

#[test]
fn the_selection_changes_on_the_way() {
    run(async {
        let torrent = mixed();
        let seed = User::seed(&torrent).started();
        seed.complete().await;
        let mut user = User::new(&torrent).knows(&[&seed]);
        user.selected = Some(vec![0]);
        user.start();
        user.complete().await;
        assert!(user.files().iter().all(|name| name == "Mixed/one.bin" || name == "Mixed/.unselected.part"));
        user.running().select(vec![0, 1, 2, 3]);
        user.wait("a new start", |user| {
            user.phases().iter().filter(|phase| **phase == TorrentPhase::Complete).count() == 2
        })
        .await;
        user.stop().await;
        assert_eq!(user.files(), ["Mixed/empty", "Mixed/one.bin", "Mixed/sub/tiny.txt", "Mixed/sub/two.bin"]);
        torrent.files[1].content.assert_file(&user.folder.path().join("Mixed/sub/two.bin"));
    });
}

#[test]
fn nobody_is_there() {
    run(async {
        let tracker = Tracker::start().await;
        let torrent = mixed().tracker(tracker.http());
        let mut user = User::new(&torrent).started();
        user.wait("the tracker", |_| !tracker.announces().is_empty()).await;
        sleep(Duration::from_millis(300)).await;
        assert_eq!(user.phases(), [TorrentPhase::Connecting]);
        assert_eq!(user.running().numbers().problem, None);
        user.stop().await;
        let last = tracker.announces().pop().unwrap();
        assert_eq!((last.event.as_str(), last.left), ("stopped", torrent.size()));
        assert!(user.files().iter().all(|name| name == "Mixed/empty"));
    });
}

#[test]
fn trackers_are_heard() {
    run(async {
        let tracker = Tracker::start().await;
        tracker.fail(Some("unregistered torrent"));
        let torrent = mixed().private().tracker(tracker.http());
        let mut user = User::new(&torrent).started();
        user.wait("the reason", |user| user.running().numbers().problem.is_some()).await;
        let problem = user.running().numbers().problem.unwrap();
        assert_eq!(problem, "tracker 127.0.0.1: it says \"unregistered torrent\"");
        user.stop().await;
    });
}

#[test]
fn udp_trackers_work_as_well() {
    run(async {
        let tracker = Tracker::start().await;
        let torrent = mixed().tracker(tracker.udp());
        let seed = User::seed(&torrent).started();
        seed.wait("the tracker", |_| !tracker.announces().is_empty()).await;
        let user = User::new(&torrent).started();
        user.complete().await;
        torrent.assert_files(user.folder.path());
        assert_eq!(tracker.announces()[0].event, "started");
        assert_eq!(tracker.announces()[0].port, seed.address().port());
    });
}
