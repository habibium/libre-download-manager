use std::time::{Duration, Instant};

use ldm_engine::types::{DownloadId, DownloadState, EngineEvent};
use ldm_testserver::{Handle, Resource, content_for};
use tokio::time::sleep;

use crate::support::*;

fn slow_file(t: &Fixture, name: &str) -> Handle {
    let path = format!("/{name}.bin");
    t.server.mount(&path, Resource::new(content_for(&path, 4 * MB)).throttle(200 * KB))
}

fn active(t: &Fixture) -> Vec<DownloadId> {
    t.engine.list().iter().filter(|info| info.state.is_active()).map(|info| info.id).collect()
}

#[test]
fn never_more_than_allowed_and_in_order() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(2))).await;
        let (_, mut events) = t.engine.subscribe();
        let mut files = Vec::new();
        for index in 0..6 {
            let path = format!("/{index}.bin");
            files.push(t.server.mount(&path, Resource::new(content_for(&path, MB)).throttle(500 * KB)));
        }
        let mut ids = Vec::new();
        for file in &files {
            ids.push(t.add(file.url()).await);
        }
        while t.engine.is_busy() {
            assert!(active(&t).len() <= 2);
            assert!(files.iter().filter(|file| file.active() > 0).count() <= 2);
            sleep(Duration::from_millis(5)).await;
        }
        for (id, file) in ids.iter().zip(&files) {
            t.delivers(*id, file.content()).await;
        }

        let mut started = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let EngineEvent::Updated(info) = event
                && info.state.is_active()
                && !started.contains(&info.id)
            {
                started.push(info.id);
            }
        }
        assert_eq!(started, ids);
    });
}

#[test]
fn pausing_frees_the_slot() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let first = t.add(slow_file(&t, "first").url()).await;
        let second = t.add(slow_file(&t, "second").url()).await;
        t.state(first, DownloadState::Downloading).await;
        assert_eq!(t.get(second).state, DownloadState::Queued);

        t.engine.pause(first).await.unwrap();
        t.state(second, DownloadState::Downloading).await;
        t.engine.resume(first).await.unwrap();
        sleep(Duration::from_millis(200)).await;
        assert_eq!((active(&t), t.get(first).state), (vec![second], DownloadState::Queued));

        t.engine.cancel(second).await.unwrap();
        t.state(first, DownloadState::Downloading).await;
    });
}

#[test]
fn a_queued_download_can_be_paused_and_cancelled() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let first = t.add(slow_file(&t, "first").url()).await;
        let (second_file, third_file) = (slow_file(&t, "second"), slow_file(&t, "third"));
        let second = t.add(second_file.url()).await;
        let third = t.add(third_file.url()).await;
        t.state(first, DownloadState::Downloading).await;
        assert_eq!(t.engine.pause(second).await.unwrap().state, DownloadState::Paused);
        assert_eq!(t.engine.cancel(third).await.unwrap().state, DownloadState::Cancelled);
        t.engine.remove(first, false).await.unwrap();
        sleep(Duration::from_millis(200)).await;
        assert!(second_file.hits().is_empty() && third_file.hits().is_empty());
        assert!(!t.engine.is_busy());
    });
}

#[test]
fn a_failure_frees_the_slot() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let bad = t.add(t.server.url("/missing.bin")).await;
        let file = t.server.file("/good.bin", MB);
        let good = t.add(file.url()).await;
        t.delivers(good, file.content()).await;
        t.failed(bad).await;
    });
}

#[test]
fn raising_the_limit_starts_more() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let mut ids = Vec::new();
        for name in ["a", "b", "c", "d"] {
            ids.push(t.add(slow_file(&t, name).url()).await);
        }
        t.state(ids[0], DownloadState::Downloading).await;
        t.engine.update_settings(patch(|s| s.max_concurrent = Some(3))).await.unwrap();
        t.state(ids[2], DownloadState::Downloading).await;
        assert_eq!(active(&t), ids[..3]);
        assert_eq!(t.get(ids[3]).state, DownloadState::Queued);
    });
}

#[test]
fn pause_all_and_resume_all() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(2))).await;
        let small = t.server.file("/done.bin", KB);
        let done = t.add(small.url()).await;
        t.completed(done).await;
        let bad = t.add(t.server.url("/missing.bin")).await;
        t.failed(bad).await;
        let files = ["a", "b", "c"].map(|name| slow_file(&t, name));
        let mut ids = Vec::new();
        for file in &files {
            ids.push(t.add(file.url()).await);
        }
        let cancelled = t.add(slow_file(&t, "cancelled").url()).await;
        t.engine.cancel(cancelled).await.unwrap();
        t.state(ids[1], DownloadState::Downloading).await;

        t.engine.pause_all().await.unwrap();
        for id in &ids {
            assert_eq!(t.get(*id).state, DownloadState::Paused);
        }
        assert!(!t.engine.is_busy());
        eventually("closed connections", || files.iter().all(|file| file.active() == 0)).await;

        t.engine.resume_all().await.unwrap();
        assert!(t.engine.is_busy());
        for file in &files {
            file.update(|resource| resource.throttle = 0);
        }
        for (id, file) in ids.iter().zip(&files) {
            t.delivers(*id, file.content()).await;
        }
        assert_eq!(t.get(done).state, DownloadState::Completed);
        assert_eq!(t.get(bad).state, DownloadState::Failed);
        assert_eq!(t.get(cancelled).state, DownloadState::Cancelled);
        assert_eq!(small.hits().len(), 1);
    });
}

#[test]
fn hundreds_of_small_files() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(10))).await;
        let start = Instant::now();
        let mut downloads = Vec::new();
        for index in 0..300 {
            let file = t.server.file(&format!("/{index}.bin"), 5 * KB + index);
            downloads.push((t.add(file.url()).await, file));
        }
        for (id, file) in downloads {
            t.delivers(id, file.content()).await;
        }
        assert_eq!(t.files().len(), 300);
        // Syncing takes 35 ms on some Windows machines.
        let limit = Duration::from_secs(if cfg!(windows) { 30 } else { 10 });
        assert!(start.elapsed() < limit, "{:?}", start.elapsed());
    });
}

#[test]
fn start_paused() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", MB);
        let info = t.engine.add(request(file.url(), |r| r.start_paused = true)).await.unwrap();
        assert_eq!((info.state, info.filename.as_str()), (DownloadState::Paused, "a.bin"));
        assert!(!t.engine.is_busy());
        sleep(Duration::from_millis(200)).await;
        assert!(file.hits().is_empty());
        t.engine.resume(info.id).await.unwrap();
        t.delivers(info.id, file.content()).await;
    });
}
