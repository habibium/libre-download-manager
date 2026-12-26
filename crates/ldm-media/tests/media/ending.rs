//! Pausing, crashing and giving up, without leaving anything behind.

use std::fs;
use std::time::{Duration, Instant};

use ldm_engine::Engine;
use ldm_engine::types::{AddRequest, DownloadState, EngineEvent, MediaRequest};

use crate::support::*;

const SLOW: [(&str, &str); 2] = [("parts", "137:400000,251:50000"), ("rate", "300000")];

fn slow(more: &[(&str, &str)]) -> String {
    video(&[&SLOW, more].concat())
}

#[test]
fn pause_and_resume() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(slow(&[("child", "1")])).await;
        fixture.progress(id, 60_000).await;
        let info = fixture.engine.pause(id).await.unwrap();
        assert_eq!((info.state, info.total), (DownloadState::Paused, Some(450_000)));
        assert!(info.downloaded >= 60_000 && !is_alive(fixture.calls()[0].pid()));
        eventually("the end of its child", || fixture.children().iter().all(|pid| !is_alive(*pid))).await;
        assert!(files_in(&fixture.root.join("state/media")).iter().all(|name| !name.starts_with("run-")));

        fixture.engine.resume(id).await.unwrap();
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == joined(&[("137", 400_000), ("251", 50_000)]));
        let starts = fixture.starts();
        assert_eq!(starts.len(), 3, "{starts:?}");
        assert!(
            !starts.contains(&"137-0".to_owned())
                || starts.iter().any(|start| start.starts_with("137-") && start != "137-0")
        );
        assert_eq!(fixture.files(), ["A video.mp4"]);
    });
}

/// The picture is complete, and part of the sound there, when it stops.
#[test]
fn the_bar_never_goes_back() {
    run(async {
        let mut fixture = Fixture::new().await;
        let url = video(&[("parts", "137:200000,251:200000"), ("rate", "400000")]);
        let id = fixture.add(url).await;
        fixture.progress(id, 300_000).await;
        fixture.engine.pause(id).await.unwrap();
        let before = fixture.engine.stats().await.total_downloaded;
        fixture.restart().await;
        let (_, mut events) = fixture.engine.subscribe();
        fixture.engine.resume(id).await.unwrap();
        fixture.completed(id).await;
        while let Ok(event) = events.try_recv() {
            if let EngineEvent::Updated(info) = event {
                assert!(info.downloaded >= 300_000, "{info:#?}");
            }
        }
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let received = fixture.engine.stats().await.total_downloaded - before;
        assert!(received <= 100_000, "{received} bytes, although most of it was there");
    });
}

#[test]
fn cancel_and_remove() {
    run(async {
        let fixture = Fixture::new().await;
        let ids = [
            fixture.add(slow(&[("n", "1"), ("child", "1")])).await,
            fixture.add(slow(&[("n", "2"), ("child", "1")])).await,
        ];
        for id in ids {
            fixture.progress(id, 20_000).await;
        }
        assert_eq!(fixture.files().len(), 2);
        assert_eq!(fixture.engine.cancel(ids[0]).await.unwrap().state, DownloadState::Cancelled);
        fixture.engine.remove(ids[1], false).await.unwrap();
        assert!(fixture.files().is_empty());
        let pids: Vec<u32> = fixture.calls().iter().map(Call::pid).chain(fixture.children()).collect();
        assert_eq!(pids.len(), 4);
        eventually("the end of all processes", || pids.iter().all(|pid| !is_alive(*pid))).await;

        fixture.engine.resume(ids[0]).await.unwrap();
        let info = fixture.completed(ids[0]).await;
        fixture.engine.remove(ids[0], true).await.unwrap();
        assert!(!info.path().exists() && fixture.files().is_empty());
    });
}

#[test]
fn a_regular_restart() {
    run(async {
        let mut fixture = Fixture::new().await;
        let id = fixture.add(slow(&[])).await;
        fixture.progress(id, 60_000).await;
        fixture.restart().await;
        assert!(!is_alive(fixture.calls()[0].pid()));
        assert!(fixture.get(id).downloaded >= 60_000);
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == joined(&[("137", 400_000), ("251", 50_000)]));
        assert_eq!(fixture.files(), ["A video.mp4"]);
    });
}

/// The runtime disappears under the engine, as if its process had been killed.
#[test]
fn a_crash() {
    run(async {
        let root = new_root();
        install_fakes(&root.join("bin"), &["yt-dlp", "ffmpeg", "qjs"]);
        let runtime = new_runtime();
        let engine = runtime.spawn(Engine::open(config(&root, options(&root)))).await.unwrap().unwrap();
        let request =
            MediaRequest { cookies: vec![cookie("session", "topsecret")], ..MediaRequest::default() };
        let request = AddRequest {
            media: Some(request),
            ..AddRequest::new(slow(&[("needs", "login"), ("child", "1")]))
        };
        let adding = engine.clone();
        let id = runtime.spawn(async move { adding.add(request).await }).await.unwrap().unwrap().id;
        let progress = engine.clone();
        eventually("progress", || progress.get(id).unwrap().downloaded >= 60_000).await;
        // The state is saved every few seconds.
        tokio::time::sleep(Duration::from_millis(200)).await;
        tokio::task::spawn_blocking(move || runtime.shutdown_timeout(Duration::from_secs(2))).await.unwrap();
        drop((engine, progress));

        let forgotten = root.join("state/media/run-0123456789abcdef");
        fs::create_dir_all(&forgotten).unwrap();
        fs::write(forgotten.join("cookies"), "topsecret").unwrap();
        let fixture = Fixture {
            engine: Engine::open(config(&root, options(&root))).await.unwrap(),
            root: root.clone(),
        };
        assert!(!forgotten.exists());
        eventually("the end of all processes", || {
            fixture.children().iter().all(|pid| !is_alive(*pid)) || fixture.children().len() > 1
        })
        .await;
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == joined(&[("137", 400_000), ("251", 50_000)]));
        assert_eq!(fixture.files(), ["A video.mp4"]);
        eventually("the state", || {
            let texts =
                tree(&root.join("state")).into_iter().filter_map(|path| fs::read_to_string(path).ok());
            texts.into_iter().all(|text| !text.contains("topsecret"))
        })
        .await;
    });
}

#[test]
fn trouble_that_passes() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(video(&[("die", "100000"), ("times", "2")])).await;
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == joined(&[("137", 200_000), ("251", 50_000)]));
        assert_eq!(fixture.calls().len(), 3);

        let error = "[fake] 1: Unable to download webpage: HTTP Error 503: Service Unavailable";
        let id = fixture.add(video(&[("error", error), ("times", "1")])).await;
        let info = fixture.wait(id, "another attempt", |info| info.state == DownloadState::Retrying).await;
        assert_eq!(info.text.status, "Retrying: the site does not answer");
        fixture.completed(id).await;
    });
}

#[test]
fn trouble_that_stays() {
    run(async {
        let fixture = Fixture::new().await;
        fixture.settings(|patch| patch.max_retries = Some(2)).await;
        let id = fixture.add(video(&[("error", "[x] 1: Read timed out.")])).await;
        assert_eq!(fixture.failed(id).await, "the site does not answer");
        assert_eq!(fixture.calls().len(), 3);
        // Another attempt would change nothing.
        let id = fixture.add(video(&[("error", "[x] 1: This video is DRM protected")])).await;
        assert_eq!(fixture.failed(id).await, "this video is protected against copying (DRM)");
        assert!(fixture.files().is_empty(), "an empty folder");
        let id = fixture.add(video(&[("unjoinable", "1")])).await;
        assert_eq!(fixture.failed(id).await, "FFmpeg could not make a file of picture and sound");
        assert_eq!(fixture.calls().len(), 5);
        let id = fixture
            .add(video(&[("error", "unable to write data: [Errno 28] No space left on device")]))
            .await;
        assert_eq!(fixture.failed(id).await, "the disk is full");
    });
}

#[test]
fn programs_that_hang() {
    run(async {
        let fixture = Fixture::with(|options| {
            let short = Duration::from_millis(1200);
            let patience = &mut options.patience;
            (patience.reading, patience.loading, patience.processing) = (short, short, short);
        })
        .await;
        fixture.settings(|patch| patch.max_retries = Some(1)).await;
        for (stage, expected) in [
            ("page", "yt-dlp has not found anything for minutes"),
            ("data", "the site stopped sending"),
            ("join", "FFmpeg could not make a file of picture and sound"),
        ] {
            let id = fixture.add(video(&[("hang", stage), ("parts", "1:50000")])).await;
            assert_eq!(fixture.failed(id).await, expected);
        }
        let pids: Vec<u32> = fixture.calls().iter().map(Call::pid).collect();
        eventually("the end of all processes", || pids.iter().all(|pid| !is_alive(*pid))).await;
    });
}

#[test]
fn a_drive_that_is_gone() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(slow(&[])).await;
        fixture.progress(id, 20_000).await;
        fixture.engine.pause(id).await.unwrap();
        fs::rename(fixture.downloads(), fixture.root.join("elsewhere")).unwrap();
        fixture.engine.resume(id).await.unwrap();
        assert_eq!(fixture.failed(id).await, "the download folder is not available");
        fs::rename(fixture.root.join("elsewhere"), fixture.downloads()).unwrap();
        fixture.engine.resume(id).await.unwrap();
        fixture.completed(id).await;
        assert!(!fixture.starts().is_empty() && fixture.files() == ["A video.mp4"]);
    });
}

#[test]
#[cfg(unix)]
fn a_folder_that_is_not_ours() {
    use std::os::unix::fs::PermissionsExt;
    run(async {
        let fixture = Fixture::new().await;
        // Root may write anywhere.
        if fs::metadata("/proc/self").is_ok_and(|own| std::os::unix::fs::MetadataExt::uid(&own) == 0) {
            return;
        }
        fs::set_permissions(fixture.downloads(), fs::Permissions::from_mode(0o500)).unwrap();
        let id = fixture.add(video(&[])).await;
        assert_eq!(fixture.failed(id).await, "no permission to write to the download folder");
        fs::set_permissions(fixture.downloads(), fs::Permissions::from_mode(0o700)).unwrap();
    });
}

#[test]
fn stopping_does_not_take_long() {
    run(async {
        let fixture = Fixture::new().await;
        for stage in ["page", "data", "join"] {
            let id = fixture.add(video(&[("hang", stage)])).await;
            let calls = fixture.calls().len();
            eventually("the call", || fixture.calls().len() >= calls.max(1)).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            let start = Instant::now();
            fixture.engine.cancel(id).await.unwrap();
            assert!(start.elapsed() < Duration::from_secs(2), "{stage}: {:?}", start.elapsed());
        }
        assert!(fixture.files().is_empty());
    });
}
