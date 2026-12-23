//! The torrent commands with the real engine, and with a user on this computer who has the files.
#![cfg(unix)]

mod support;
#[path = "../../ldm-torrent/tests/swarm/support.rs"]
#[allow(dead_code)]
mod swarm;

use std::fs;

use ldm_testserver::Content;
use ldm_testserver::torrent::{TestTorrent, Tracker};
use serde_json::Value;
use support::{Home, eventually, text};
use swarm::User;

#[test]
fn from_the_list_of_files_to_the_disk() {
    let files = [
        ("one.bin", Content::new(1, 700_000)),
        ("two.bin", Content::new(2, 500_000)),
        ("read me.txt", Content::new(3, 90)),
    ];
    let torrent = TestTorrent::folder("Things", &files);
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let (_seed, link, _tracker) = runtime.block_on(async {
        let (seed, tracker) = (User::seed(&torrent).started(), Tracker::start().await);
        seed.complete().await;
        let link = tracker.magnet(&torrent, &[seed.address()]);
        (seed, link, tracker)
    });
    let home = Home::new();
    let run = |arguments: &[&str]| {
        // Nobody outside has to know about this.
        let output = home.ldm(arguments).env("LDM_TORRENT_NODES", "").output().unwrap();
        assert!(output.status.success(), "{arguments:?}: {}", text(&output.stderr));
        text(&output.stdout)
    };
    let list = run(&["files", &link]);
    assert!(list.starts_with("Things") && list.contains(" 1  [x]") && list.contains("read me.txt"), "{list}");
    fs::write(home.path().join("things.torrent"), torrent.content()).unwrap();
    assert_eq!(run(&["files", "things.torrent"]), list);

    let added = run(&["add", &link, "--files", "1,3", "--follow"]);
    assert!(added.contains("Seeding"), "{added}");
    let list = run(&["files", "1"]);
    let marks: Vec<bool> =
        list.lines().filter(|line| line.contains('[')).map(|line| line.contains("[x]")).collect();
    assert_eq!(marks, [true, false, true], "{list}");
    run(&["files", "1", "--select", "1-3"]);
    eventually("the other file", || run(&["list"]).contains("Seeding"));
    let info: Value = serde_json::from_str(&run(&["info", "1", "--json"])).unwrap();
    assert_eq!(info["download"]["downloaded"], 1_200_090);
    let folder = info["download"]["directory"].as_str().unwrap().to_owned();
    torrent.assert_files(folder.as_ref());
    assert!(run(&["info", "1"]).contains(&torrent.hash_text()));
    assert!(run(&["pause", "1"]).contains("Things"));
    assert!(run(&["list"]).contains("Completed"));
    run(&["remove", "1", "--delete-file"]);
    assert!(!std::path::Path::new(&folder).join("Things").exists());
}
