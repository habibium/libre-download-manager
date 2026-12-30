use std::fs;
use std::path::Path;
use std::time::Duration;

use ldm_engine::types::{DownloadInfo, DownloadState, EngineEvent, SettingsPatch};
use ldm_testserver::{Body, Handle, Resource};
use tokio::time::sleep;

use crate::support::*;

fn sample(name: &str) -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../ldm-archive/tests/data").join(name)).unwrap()
}

fn mount(t: &Fixture, path: &str, content: Vec<u8>) -> Handle {
    let mut resource = Resource::html("").content_type("application/octet-stream");
    resource.body = Body::Bytes(content.into());
    t.server.mount(path, resource)
}

fn unpacking() -> SettingsPatch {
    patch(|s| s.unpack = Some(true))
}

/// Enough that there is time to interrupt it, but not half a minute on a virtual machine. Windows needs far longer to
/// create a file.
const MANY: usize = if cfg!(windows) {
    1500
} else if cfg!(target_os = "macos") {
    2000
} else {
    20_000
};

/// Four bytes in each file, so that it takes a while.
fn many_files(count: usize) -> Vec<u8> {
    let mut tar = Vec::new();
    for index in 0..count {
        let mut block = [0; 512];
        let name = format!("many/{index}.txt");
        block[..name.len()].copy_from_slice(name.as_bytes());
        block[100..108].copy_from_slice(b"0000644\0");
        block[124..136].copy_from_slice(b"00000000004\0");
        block[156] = b'0';
        block[148..156].fill(b' ');
        let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
        block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        tar.extend(block);
        tar.extend(b"text");
        tar.resize(tar.len().next_multiple_of(512), 0);
    }
    tar.extend([0; 1024]);
    tar
}

#[test]
fn finished_archives_are_unpacked() {
    run(async {
        let t = Fixture::with(unpacking()).await;
        for (name, folder) in [("info-zip.zip", "info-zip"), ("gnu.tar.gz", "gnu"), ("7zip.7z", "7zip")] {
            let (_, mut events) = t.engine.subscribe();
            let id = t.add(mount(&t, &format!("/{name}"), sample(name)).url()).await;
            let info = t.wait(id, "the content", |info| info.unpacked.is_some()).await;
            assert_eq!(info.unpacked, Some(t.downloads().join(folder)));
            assert_eq!((info.state, info.error.as_ref()), (DownloadState::Completed, None));
            assert_eq!(fs::read_to_string(t.downloads().join(folder).join("a.txt")).unwrap(), "hello\n");
            assert_eq!(fs::read(info.path()).unwrap(), sample(name), "the archive stays");

            // Never completed before it is over.
            let mut states = Vec::new();
            while let Ok(event) = events.try_recv() {
                if let EngineEvent::Updated(info) = event
                    && states.last() != Some(&(info.state, info.text.status.clone()))
                {
                    states.push((info.state, info.text.status));
                }
            }
            let end = &states[states.len() - 2..];
            let expected =
                [(DownloadState::Processing, "Unpacking"), (DownloadState::Completed, "Completed")];
            assert_eq!(end, expected.map(|(state, status)| (state, status.to_owned())), "{states:?}");
            assert_eq!(states.iter().filter(|(state, _)| *state == DownloadState::Completed).count(), 1);
        }
        assert_eq!(t.files(), ["7zip", "7zip.7z", "gnu", "gnu.tar.gz", "info-zip", "info-zip.zip"]);
        // Other files are left alone, also those that are archives inside.
        let id = t.add(mount(&t, "/app.apk", sample("info-zip.zip")).url()).await;
        assert_eq!(t.completed(id).await.unpacked, None);
        assert!(!t.engine.is_busy());
    });
}

#[test]
fn for_a_single_download() {
    run(async {
        let t = Fixture::new().await;
        let url = mount(&t, "/a.zip", sample("info-zip.zip")).url();
        let id = t.add_request(request(&url, |r| r.unpack = Some(true))).await;
        t.wait(id, "the content", |info| info.unpacked.is_some()).await;
        t.engine.update_settings(unpacking()).await.unwrap();
        let id = t.add_request(request(&url, |r| r.unpack = Some(false))).await;
        assert_eq!(t.completed(id).await.unpacked, None);

        // By hand, more than once, and never over something else.
        fs::write(t.downloads().join("a (1)"), "mine").unwrap();
        for folder in ["a (1) (1)", "a (1) (2)"] {
            let info = t.engine.unpack(id).await.unwrap();
            assert_eq!((info.state, info.finished_at.is_some()), (DownloadState::Processing, true));
            let folder = t.downloads().join(folder);
            t.wait(id, "the content", |info| info.unpacked.as_ref() == Some(&folder)).await;
        }
        assert_eq!(fs::read_to_string(t.downloads().join("a (1)")).unwrap(), "mine");
    });
}

#[test]
fn what_cannot_be_unpacked_by_hand() {
    run(async {
        let t = Fixture::new().await;
        for (path, reason) in [("/a.bin", "not an archive"), ("/a.rar", "another program")] {
            let id = t.add(t.server.file(path, KB).url()).await;
            t.completed(id).await;
            let error = t.engine.unpack(id).await.unwrap_err().to_string();
            assert!(error.contains(reason), "{error}");
        }
        let file = t.server.file("/b.zip", KB);
        let id = t.add_request(request(file.url(), |r| r.start_paused = true)).await;
        assert!(t.engine.unpack(id).await.is_err());
    });
}

/// The download itself is fine.
async fn refused(t: &Fixture, path: &str, content: Vec<u8>) -> DownloadInfo {
    let id = t.add(mount(t, path, content.clone()).url()).await;
    let info = t.wait(id, "a reason", |info| info.error.is_some()).await;
    assert_eq!((info.state, info.unpacked.as_ref()), (DownloadState::Completed, None));
    assert_eq!(fs::read(info.path()).unwrap(), content);
    info
}

#[test]
fn passwords_and_damage() {
    run(async {
        let mut t = Fixture::with(patch(|s| (s.unpack, s.delete_unpacked) = (Some(true), Some(true)))).await;
        let info = refused(&t, "/secret.7z", sample("encrypted.7z")).await;
        assert_eq!(info.error.as_deref(), Some("Not unpacked: the archive needs a password"));
        assert_eq!(info.text.summary, "162 B · Not unpacked: the archive needs a password");
        let mut damaged = sample("gnu.tar.gz");
        damaged.truncate(300);
        let info = refused(&t, "/short.tar.gz", damaged).await;
        assert_eq!(info.error.as_deref(), Some("Not unpacked: the archive is damaged"));
        let info = refused(&t, "/page.zip", b"<html>Log in</html>".to_vec()).await;
        assert!(info.error.unwrap().ends_with("not an archive that can be unpacked"));
        assert_eq!(t.files(), ["page.zip", "secret.7z", "short.tar.gz"], "nothing is left of the attempts");
        t.restart().await;
        assert!(t.get(info.id).error.is_some());
        assert!(!t.engine.is_busy());
    });
}

#[test]
fn unpacked_archives_can_go() {
    run(async {
        let t = Fixture::with(patch(|s| (s.unpack, s.delete_unpacked) = (Some(true), Some(true)))).await;
        let archive = many_files(3);
        let id = t.add(mount(&t, "/a.tar", archive.clone()).url()).await;
        t.wait(id, "the content", |info| info.unpacked.is_some()).await;
        assert_eq!(t.files(), ["a"]);
        assert!(t.engine.unpack(id).await.is_err(), "there is nothing left to unpack");
        // Whatever gets this name later is not the file of this download.
        fs::write(t.downloads().join("a.tar"), "mine").unwrap();
        t.engine.remove(id, true).await.unwrap();
        assert_eq!(t.files(), ["a", "a.tar"]);
        assert_eq!(files_in(&t.downloads().join("a")).len(), 3);
    });
}

/// As with `tar`, only the first archive counts. The other one would be gone.
#[test]
fn an_archive_with_more_behind_its_end_stays() {
    run(async {
        let t = Fixture::with(patch(|s| (s.unpack, s.delete_unpacked) = (Some(true), Some(true)))).await;
        let both = [many_files(1), many_files(2)].concat();
        let id = t.add(mount(&t, "/both.tar", both).url()).await;
        t.wait(id, "the content", |info| info.unpacked.is_some()).await;
        assert_eq!(t.files(), ["both", "both.tar"]);
        assert_eq!(files_in(&t.downloads().join("both")), ["0.txt"]);
    });
}

#[test]
fn stopping_it_leaves_the_archive() {
    run(async {
        let t = Fixture::new().await;
        let id = t.add(mount(&t, "/many.tar", many_files(MANY)).url()).await;
        t.completed(id).await;
        for index in 0..3 {
            t.engine.unpack(id).await.unwrap();
            assert!(t.engine.unpack(id).await.is_err(), "it is at work already");
            assert!(t.engine.is_busy() && t.engine.is_running());
            t.wait(id, "progress", |info| info.downloaded > 0 && info.downloaded < info.total.unwrap()).await;
            t.engine.clear_finished().await.unwrap();
            let info = match index {
                0 => t.engine.pause(id).await.unwrap(),
                1 => t.engine.cancel(id).await.unwrap(),
                _ => break,
            };
            assert_eq!((info.state, info.error, info.unpacked), (DownloadState::Completed, None, None));
            assert_eq!(t.files(), ["many.tar"]);
        }
        t.engine.remove(id, true).await.unwrap();
        assert!(t.files().is_empty());
        assert!(!t.engine.is_busy());
    });
}

#[test]
fn it_goes_on_after_a_restart() {
    run(async {
        let mut t = Fixture::with(unpacking()).await;
        let id = t.add(mount(&t, "/many.tar", many_files(MANY)).url()).await;
        t.wait(id, "progress", |info| info.state == DownloadState::Processing && info.downloaded > 0).await;
        t.restart().await;
        assert_eq!(t.get(id).state, DownloadState::Processing);
        t.wait(id, "the content", |info| info.unpacked.is_some()).await;
        assert_eq!(t.files(), ["many", "many.tar"]);
        assert_eq!(files_in(&t.downloads().join("many")).len(), MANY);
    });
}

#[test]
fn a_crash_leaves_nothing_behind() {
    run(async {
        let t = Fixture::new().await;
        let url = mount(&t, "/many.tar", many_files(MANY)).url();
        let root = new_root();
        let first = Crashable::open(&root).await;
        first.update_settings(unpacking()).await;
        let id = first.add(request(url, |_| {})).await;
        wait_on(&first.engine, id, "progress", |info| {
            info.state == DownloadState::Processing && info.downloaded > 0
        })
        .await;
        // The state of an engine that was killed: it does not know how far it was.
        let saved = fs::read(root.join(format!("state/downloads/{id}.json"))).unwrap();
        first.engine.shutdown().await;
        first.crash().await;
        let downloads = root.join("downloads");
        let record: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        let left = record["plan"]["unpacking"]["folder"].as_str().unwrap().to_owned();
        for attempt in 1..=2 {
            fs::create_dir_all(downloads.join(&left)).unwrap();
            fs::write(downloads.join(&left).join("half"), "x").unwrap();
            let mut record = record.clone();
            record["plan"]["unpacking"]["count"] = attempt.into();
            fs::write(root.join(format!("state/downloads/{id}.json")), record.to_string()).unwrap();
            let next = Crashable::open(&root).await;
            let info =
                wait_on(&next.engine, id, "an end", |info| info.unpacked.is_some() || info.error.is_some())
                    .await;
            assert_eq!(info.unpacked.is_some(), attempt == 1, "{info:?}");
            eventually("the old folder to go", || !downloads.join(&left).exists()).await;
            next.engine.shutdown().await;
            next.crash().await;
        }
        assert_eq!(files_in(&downloads), ["many", "many.tar"]);
    });
}

#[test]
fn one_after_the_other_and_not_in_the_way() {
    run(async {
        let t = Fixture::with(patch(|s| (s.unpack, s.max_concurrent) = (Some(true), Some(1)))).await;
        let archive = many_files(MANY / 2);
        let first = t.add(mount(&t, "/first.tar", archive.clone()).url()).await;
        let second = t.add(mount(&t, "/second.tar", archive).url()).await;
        let file = t.server.file("/c.bin", MB);
        let third = t.add(file.url()).await;
        t.delivers(third, file.content()).await;
        for id in [first, second] {
            t.wait(id, "the content", |info| info.unpacked.is_some()).await;
        }
        sleep(Duration::from_millis(50)).await;
        assert_eq!(t.files(), ["c.bin", "first", "first.tar", "second", "second.tar"]);
    });
}

/// The one at work may take hours.
#[test]
fn an_archive_that_waits_obeys() {
    run(async {
        let mut t = Fixture::new().await;
        let first = t.add(mount(&t, "/first.tar", many_files(2 * MANY)).url()).await;
        let second = t.add(mount(&t, "/second.tar", many_files(3)).url()).await;
        for id in [first, second] {
            t.completed(id).await;
        }
        t.engine.unpack(first).await.unwrap();
        t.wait(first, "progress", |info| info.downloaded > 0).await;
        for index in 0..3 {
            assert_eq!(t.engine.unpack(second).await.unwrap().state, DownloadState::Processing);
            let info = match index {
                0 => t.engine.pause(second).await.unwrap(),
                1 => t.engine.cancel(second).await.unwrap(),
                _ => break,
            };
            assert_eq!((info.state, info.error, info.unpacked), (DownloadState::Completed, None, None));
        }
        assert_eq!(t.get(first).state, DownloadState::Processing);

        // Both go on after a restart.
        t.restart().await;
        for id in [first, second] {
            t.wait(id, "the content", |info| info.unpacked.is_some()).await;
        }
        t.engine.unpack(first).await.unwrap();
        t.wait(first, "progress", |info| info.downloaded > 0).await;
        t.engine.unpack(second).await.unwrap();
        t.engine.remove(second, true).await.unwrap();
        assert_eq!(t.get(first).state, DownloadState::Processing);
        t.engine.pause(first).await.unwrap();
        assert_eq!(t.files(), ["first", "first.tar", "second"]);
    });
}
