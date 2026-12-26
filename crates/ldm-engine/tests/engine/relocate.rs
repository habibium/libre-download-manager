//! Other names and folders for files, at any time.

use std::fs;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

use ldm_engine::Error;
use ldm_engine::types::DownloadState;
#[cfg(target_os = "linux")]
use ldm_engine::types::EngineEvent;
use ldm_testserver::{Framing, Resource, content_for};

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
