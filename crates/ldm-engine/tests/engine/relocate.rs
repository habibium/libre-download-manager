//! Other names and folders for files, at any time.

use std::fs;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::time::Duration;

use ldm_engine::Error;
use ldm_engine::types::{DownloadState, EngineEvent};
use ldm_testserver::{Body, Framing, Resource, Times, content_for};
#[cfg(target_os = "linux")]
use tokio::time::timeout;

use crate::support::*;

fn slow(size: u64) -> Resource {
    Resource::new(content_for("/a.zip", size)).throttle(MB)
}

/// A folder on another drive, if this computer has one for that.
#[cfg(target_os = "linux")]
fn other_drive() -> Option<tempfile::TempDir> {
    use std::os::unix::fs::MetadataExt;
    let folder = tempfile::Builder::new().prefix("ldm-test").tempdir_in("/dev/shm").ok()?;
    let here = fs::metadata(new_root()).unwrap().dev();
    (fs::metadata(folder.path()).unwrap().dev() != here).then_some(folder)
}

#[test]
fn finished_files() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.zip", MB);
        let id = t.add(t.server.file("/a.zip", MB).url()).await;
        t.completed(id).await;
        let info = t.engine.relocate(id, Some("b".into()), None).await.unwrap();
        assert_eq!((info.filename.as_str(), info.state), ("b.zip", DownloadState::Completed));
        content.assert_file(&t.downloads().join("b.zip"));

        // What is there already stays.
        let folder = t.root().join("else/where");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("b.zip"), "mine").unwrap();
        let info = t.engine.relocate(id, None, Some(folder.clone())).await.unwrap();
        assert_eq!(info.path(), folder.join("b (1).zip"));
        content.assert_file(&info.path());
        assert_eq!(fs::read(folder.join("b.zip")).unwrap(), b"mine");
        assert!(t.files().is_empty());

        let info = t.engine.relocate(id, Some("../../evil.zip".into()), None).await.unwrap();
        assert_eq!(info.path(), folder.join("evil.zip"));
        assert!(matches!(t.engine.relocate(id, Some("..".into()), None).await, Err(Error::Invalid(_))));
        assert!(matches!(t.engine.relocate(id, None, Some("x".into())).await, Err(Error::Invalid(_))));
        fs::remove_file(info.path()).unwrap();
        assert!(matches!(t.engine.relocate(id, Some("c".into()), None).await, Err(Error::WrongState(_))));
        assert_eq!(t.get(id).filename, "evil.zip");
    });
}

#[test]
fn unfinished_files() {
    run(async {
        let mut t = Fixture::new().await;
        let file = t.server.mount("/a.zip", slow(8 * MB));
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        t.engine.pause(id).await.unwrap();
        let folder = t.root().join("new");
        let info = t.engine.relocate(id, Some("b".into()), Some(folder.clone())).await.unwrap();
        assert_eq!((info.path(), info.state), (folder.join("b.zip"), DownloadState::Paused));
        assert_eq!(files_in(&folder), ["b.zip.part"]);
        assert!(t.files().is_empty());
        t.restart().await;
        file.update(|resource| resource.throttle = 0);
        t.engine.resume(id).await.unwrap();
        assert_eq!(t.delivers(id, file.content()).await.path(), folder.join("b.zip"));
        assert_little_waste(&file, 2 * MB);

        // Nothing is there yet.
        let id = t.add_request(request(file.url(), |r| r.start_paused = true)).await;
        t.engine.relocate(id, Some("c.zip".into()), Some(folder.clone())).await.unwrap();
        t.engine.resume(id).await.unwrap();
        assert_eq!(t.delivers(id, file.content()).await.path(), folder.join("c.zip"));
    });
}

#[test]
fn running_downloads() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.mount("/a.zip", slow(12 * MB));
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        let before = file.hits().len();
        let info = t.engine.relocate(id, Some("b".into()), None).await.unwrap();
        assert_eq!((info.filename.as_str(), info.state), ("b.zip", DownloadState::Downloading));
        // Not even interrupted.
        assert!(file.hits().len() <= before + 4);
        let downloaded = t.get(id).downloaded;
        let folder = t.root().join("new");
        let info = t.engine.relocate(id, None, Some(folder.clone())).await.unwrap();
        assert!(info.state.is_active() && info.directory == folder, "{info:#?}");
        assert!(t.get(id).downloaded >= downloaded.min(2 * MB), "lost its progress");
        file.update(|resource| resource.throttle = 0);
        assert_eq!(t.delivers(id, file.content()).await.path(), folder.join("b.zip"));
        assert_little_waste(&file, 5 * MB);
        assert!(t.files().is_empty());
    });
}

/// Sorting by category must not take back what somebody has chosen.
#[test]
fn a_chosen_folder_counts_more_than_the_category() {
    run(async {
        let t = Fixture::with(patch(|s| s.sort_into_folders = Some(true))).await;
        let file = t.server.file("/a.mp4", MB);
        let sorted = t.add_request(request(file.url(), |r| r.start_paused = true)).await;
        assert_eq!(t.get(sorted).directory, t.downloads().join("Videos"));
        let renamed = t.engine.relocate(sorted, Some("b.mp3".into()), None).await.unwrap();
        assert_eq!(renamed.category.as_deref(), Some("music"));
        let folder = t.root().join("mine");
        t.engine.relocate(sorted, None, Some(folder.clone())).await.unwrap();
        t.engine.resume(sorted).await.unwrap();
        assert_eq!(t.delivers(sorted, file.content()).await.path(), folder.join("b.mp3"));
    });
}

/// Without parts, an interruption would cost everything.
#[test]
fn running_downloads_that_cannot_be_resumed() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.mount("/a.zip", slow(3 * MB).unknown_length(Framing::Chunked));
        let id = t.add(file.url()).await;
        t.progress(id, MB).await;
        let folder = t.root().join("new");
        let info = t.engine.relocate(id, Some("b".into()), Some(folder.clone())).await.unwrap();
        assert_eq!((info.path(), info.state), (folder.join("b.zip"), DownloadState::Downloading));
        t.completed(id).await;
        eventually("the move", || folder.join("b.zip").exists() && !t.engine.is_busy()).await;
        file.content().assert_file(&folder.join("b.zip"));
        assert!(t.files().is_empty());
        assert_eq!(file.hits().len(), 1);
        assert_eq!(t.get(id).path(), folder.join("b.zip"));
    });
}

/// The new folder waits for the end of the file, whatever happens until then.
#[test]
fn a_new_folder_is_not_forgotten() {
    run(async {
        let mut t = Fixture::new().await;
        let file = t.server.mount("/a.zip", slow(3 * MB).unknown_length(Framing::Chunked));
        let id = t.add(file.url()).await;
        t.progress(id, 500 * KB).await;
        let folder = t.root().join("new");
        assert_eq!(t.engine.relocate(id, None, Some(folder.clone())).await.unwrap().directory, folder);
        assert_eq!(t.engine.pause(id).await.unwrap().directory, folder);
        t.engine.resume(id).await.unwrap();
        t.progress(id, 500 * KB).await;
        // Another name says nothing about the folder.
        let info = t.engine.relocate(id, Some("b".into()), None).await.unwrap();
        assert_eq!(info.path(), folder.join("b.zip"));
        t.restart().await;
        assert_eq!(t.get(id).directory, folder);
        let chunked = || slow(3 * MB).unknown_length(Framing::Chunked);
        file.update(|resource| *resource = chunked().fail(404, Times::always()));
        t.failed(id).await;
        assert_eq!(t.get(id).directory, folder);
        file.update(|resource| *resource = chunked().throttle(0));
        t.engine.resume(id).await.unwrap();
        assert_eq!(t.completed(id).await.path(), folder.join("b.zip"));
        file.content().assert_file(&folder.join("b.zip"));
        assert!(t.files().is_empty());
    });
}

/// Apps and programs open the file as soon as they hear of it.
#[test]
fn completed_is_said_when_the_file_is_in_its_folder() {
    run(async {
        let t = Fixture::with(patch(|s| (s.unpack, s.delete_unpacked) = (Some(true), Some(true)))).await;
        let archive = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ldm-archive/tests/data/info-zip.zip");
        for (path, content) in [("/a.bin", vec![7; MB as usize]), ("/a.zip", fs::read(archive).unwrap())] {
            let mut resource = slow(0).unknown_length(Framing::Chunked).throttle(content.len() as u64);
            resource.body = Body::Bytes(content.into());
            let id = t.add(t.server.mount(path, resource).url()).await;
            t.progress(id, 100).await;
            let folder = t.root().join("new");
            t.engine.relocate(id, None, Some(folder.clone())).await.unwrap();
            let (_, mut events) = t.engine.subscribe();
            let mut before = None;
            let info = loop {
                if let EngineEvent::Updated(info) = events.recv().await.unwrap() {
                    if info.state == DownloadState::Completed {
                        break info;
                    }
                    before = Some(info.state);
                }
            };
            assert_eq!(before, Some(DownloadState::Processing), "{path}");
            assert_eq!(info.directory, folder);
            match path {
                "/a.bin" => assert!(info.path().exists()),
                _ => assert!(info.unpacked.is_some_and(|there| there == folder.join("a") && there.exists())),
            }
            assert!(!t.engine.is_busy());
        }
        assert!(t.files().is_empty());
    });
}

/// The file is fine where it is.
#[test]
fn a_folder_that_cannot_be_used_in_the_end() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.mount("/a.zip", slow(MB).unknown_length(Framing::Chunked));
        let id = t.add(file.url()).await;
        t.progress(id, 100 * KB).await;
        fs::write(t.root().join("taken"), "no folder").unwrap();
        t.engine.relocate(id, None, Some(t.root().join("taken"))).await.unwrap();
        let info = t.completed(id).await;
        assert_eq!(info.path(), t.downloads().join("a.zip"));
        file.content().assert_file(&info.path());
        assert!(info.error.is_some_and(|error| error.starts_with("Not moved: ")));
        assert!(info.text.summary.contains("Not moved: "), "{}", info.text.summary);
        // Another attempt takes that back.
        let info = t.engine.relocate(id, None, Some(t.root().join("free"))).await.unwrap();
        assert_eq!((info.path(), info.error), (t.root().join("free/a.zip"), None));
    });
}

/// Windows and the Mac do not tell the cases apart, and neither does a tmpfs that is mounted with `casefold`.
#[test]
fn a_name_can_change_its_case() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/REPORT.bin", 4 * MB);
        let file = t.server.mount("/REPORT.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 500 * KB).await;
        t.engine.pause(id).await.unwrap();
        let info = t.engine.relocate(id, Some("Report.bin".into()), None).await.unwrap();
        assert_eq!((info.filename.as_str(), t.files()), ("Report.bin", vec!["Report.bin.part".to_owned()]));
        file.update(|resource| resource.throttle = 0);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        let info = t.engine.relocate(id, Some("rePORT.bin".into()), None).await.unwrap();
        assert_eq!((info.filename.as_str(), t.files()), ("rePORT.bin", vec!["rePORT.bin".to_owned()]));
        content.assert_file(&info.path());
    });
}

/// Killed while it copied from a drive that is not there at the next start.
#[test]
fn an_interrupted_copy_does_not_damage_the_file() {
    run(async {
        let mut t = Fixture::new().await;
        let content = content_for("/a.zip", 8 * MB);
        let file = t.server.mount("/a.zip", Resource::new(content).throttle(4 * MB));
        let id = t.add(file.url()).await;
        t.progress(id, 3 * MB).await;
        t.engine.pause(id).await.unwrap();
        t.engine.shutdown().await;
        t.drop_engine();
        let new = t.root().join("new");
        fs::create_dir(&new).unwrap();
        fs::File::create(new.join("a.zip.part")).unwrap().set_len(8 * MB).unwrap();
        let state = t.state_dir().join(format!("downloads/{id}.json"));
        let home =
            serde_json::json!({"directory": new, "filename": "a.zip", "part": "a.zip.part", "is_copy": true});
        let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
        record["link"]["moving_to"] = home;
        fs::write(&state, record.to_string()).unwrap();
        fs::rename(t.downloads(), t.root().join("unplugged")).unwrap();

        t.reopen().await;
        file.update(|resource| resource.throttle = 0);
        t.engine.resume(id).await.unwrap();
        let info = t.failed(id).await;
        assert_eq!(info.error.as_deref(), Some("the download folder is not available"));
        assert!(!t.downloads().exists());
        // It is plugged in again.
        fs::rename(t.root().join("unplugged"), t.downloads()).unwrap();
        t.restart().await;
        assert!(files_in(&new).is_empty());
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        assert_little_waste(&file, 5 * MB);
    });
}

/// `hold` is what phones call when they lose their network.
#[cfg(target_os = "linux")]
#[test]
fn a_copy_does_not_keep_others_from_anything() {
    run(async {
        let t = Fixture::new().await;
        let Some(drive) = other_drive() else { return };
        let id = t.add(t.server.file("/a.bin", KB).url()).await;
        let path = t.completed(id).await.path();
        // Without data, so it takes time but no room.
        fs::File::options().write(true).open(&path).unwrap().set_len(40_000 * MB).unwrap();
        let running = Resource::new(content_for("/b.bin", 40 * MB)).throttle(200 * KB);
        let other = t.add(t.server.mount("/b.bin", running).url()).await;
        t.state(other, DownloadState::Downloading).await;
        let (engine, target) = (t.engine.clone(), drive.path().join("sub"));
        let moving = tokio::spawn(async move { engine.relocate(id, None, Some(target)).await });
        t.wait(id, "the copy", |info| info.state == DownloadState::Processing && info.downloaded > 0).await;
        let quickly = Duration::from_secs(3);
        timeout(quickly, t.engine.hold()).await.expect("holding waits for the copy");
        timeout(quickly, t.engine.pause(other)).await.expect("pausing waits for the copy").unwrap();
        t.engine.release();
        assert_eq!(t.get(id).state, DownloadState::Processing);
        t.engine.cancel(id).await.unwrap();
        moving.await.unwrap().unwrap_err();
    });
}

#[cfg(target_os = "linux")]
#[test]
fn to_another_drive() {
    run(async {
        let mut t = Fixture::new().await;
        let Some(drive) = other_drive() else { return };
        let size = 40 * MB;
        let content = content_for("/a.zip", size);
        let file = t.server.mount("/a.zip", Resource::new(content).throttle(8 * MB));
        let id = t.add(file.url()).await;
        t.progress(id, 10 * MB).await;
        let folder: PathBuf = drive.path().join("sub");
        let info = t.engine.relocate(id, None, Some(folder.clone())).await.unwrap();
        assert!(info.state.is_active() && t.files().is_empty(), "{:?}", t.files());
        file.update(|resource| resource.throttle = 0);
        t.delivers(id, content).await;
        assert_eq!(files_in(&folder), ["a.zip"]);
        assert_little_waste(&file, 12 * MB);

        // And back, with the progress as events.
        fs::write(t.downloads().join("a.zip"), "mine").unwrap();
        let (_, mut events) = t.engine.subscribe();
        let info = t.engine.relocate(id, None, Some(t.downloads())).await.unwrap();
        assert_eq!((info.filename.as_str(), info.state), ("a (1).zip", DownloadState::Completed));
        content.assert_file(&info.path());
        assert!(files_in(&folder).is_empty());
        while let Ok(event) = events.try_recv() {
            let EngineEvent::Updated(info) = event else { continue };
            assert!(info.state != DownloadState::Processing || info.total == Some(size));
        }
        t.restart().await;
        assert_eq!(t.get(id).path(), info.path());
    });
}

#[cfg(target_os = "linux")]
#[test]
fn a_move_that_somebody_stops() {
    run(async {
        let t = Fixture::new().await;
        let Some(drive) = other_drive() else { return };
        let size = 600 * MB;
        // Without data, so it costs nothing here, but its length has to be gone through all the same.
        let id = t.add(t.server.file("/a.bin", KB).url()).await;
        let path = t.completed(id).await.path();
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_len(size).unwrap();
        let engine = t.engine.clone();
        let folder = drive.path().join("sub");
        let target = folder.clone();
        let moving = tokio::spawn(async move { engine.relocate(id, None, Some(target)).await });
        t.wait(id, "the copy", |info| info.state == DownloadState::Processing && info.downloaded > 0).await;
        assert_eq!(t.get(id).text.status, "Moving to another drive");
        let info = t.engine.cancel(id).await.unwrap();
        assert_eq!((info.state, info.path()), (DownloadState::Completed, path.clone()));
        assert!(matches!(moving.await.unwrap(), Err(Error::WrongState(_))));
        assert!(path.exists() && files_in(&folder).is_empty());
    });
}
