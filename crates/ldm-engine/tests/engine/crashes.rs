//! Downloads that were running when the engine ended without notice, again and again.

use std::fs;
use std::path::Path;
use std::time::Duration;

use ldm_engine::types::{DownloadId, DownloadState, SettingsPatch};
use ldm_testserver::{Handle, Resource, TestServer, content_for};
use tokio::time::sleep;

use crate::support::*;

fn slow(server: &TestServer, name: &str) -> Handle {
    let path = format!("/{name}.bin");
    server.mount(&path, Resource::new(content_for(&path, 4 * MB)).throttle(200 * KB))
}

/// Ends as soon as one of them runs, and tells which.
async fn crash_at_the_start(root: &Path, ids: &[DownloadId]) -> Vec<DownloadId> {
    let engine = Crashable::open(root).await;
    let is_running = |id: &&DownloadId| engine.engine.get(**id).unwrap().state == DownloadState::Downloading;
    eventually("a start", || ids.iter().any(|id| is_running(&id))).await;
    sleep(Duration::from_millis(200)).await;
    let running = ids.iter().filter(is_running).copied().collect();
    engine.crash().await;
    running
}

#[test]
fn whoever_ends_the_engine_three_times_is_paused() {
    run(async {
        let (root, server) = (new_root(), TestServer::start().await);
        let (first, second) = (slow(&server, "first"), slow(&server, "second"));
        let engine = Crashable::open(&root).await;
        let ids =
            [engine.add(request(first.url(), |_| {})).await, engine.add(request(second.url(), |_| {})).await];
        for id in ids {
            wait_on(&engine.engine, id, "a start", |info| info.state == DownloadState::Downloading).await;
        }
        engine.crash().await;
        // Nobody knows which of them it was, so they take turns.
        for _ in 0..2 {
            assert_eq!(crash_at_the_start(&root, &ids).await, [ids[0]]);
        }

        let engine = Crashable::open(&root).await;
        let info = engine.engine.get(ids[0]).unwrap();
        assert_eq!(info.state, DownloadState::Paused);
        assert!(info.error.is_some_and(|error| error.contains("three times")));
        assert!(info.text.status.starts_with("Paused: the engine"), "{}", info.text.status);
        // The other one is not to blame.
        wait_on(&engine.engine, ids[1], "a start", |info| info.downloaded > 0).await;
        first.update(|resource| resource.throttle = 0);
        second.update(|resource| resource.throttle = 0);
        completed(&engine.engine, ids[1]).await;
        engine.engine.resume(ids[0]).await.unwrap();
        completed(&engine.engine, ids[0]).await;
        engine.engine.shutdown().await;
        engine.crash().await;
    });
}

/// A computer without power, a session that ends: that has nothing to do with the download.
#[test]
fn what_has_run_for_a_while_is_not_suspected() {
    run(async {
        let (root, server) = (new_root(), TestServer::start().await);
        let file = slow(&server, "a");
        file.update(|resource| resource.throttle = 20 * KB);
        let engine = Crashable::open(&root).await;
        let id = engine.add(request(file.url(), |_| {})).await;
        engine.crash().await;
        for _ in 0..4 {
            let engine = Crashable::open(&root).await;
            assert_ne!(engine.engine.get(id).unwrap().state, DownloadState::Paused);
            // Longer than `Timing::trial`.
            sleep(Duration::from_millis(3300)).await;
            engine.crash().await;
        }
    });
}

#[test]
fn neither_is_what_was_stopped_in_time() {
    run(async {
        let mut t = Fixture::new().await;
        let file = slow(&t.server, "a");
        let id = t.add(file.url()).await;
        for _ in 0..5 {
            t.state(id, DownloadState::Downloading).await;
            t.restart().await;
        }
        t.engine.pause(id).await.unwrap();
        for _ in 0..4 {
            t.engine.resume(id).await.unwrap();
            t.engine.pause(id).await.unwrap();
        }
        t.restart().await;
        assert_eq!(t.get(id).error, None);
        file.update(|resource| resource.throttle = 0);
        t.engine.resume(id).await.unwrap();
        t.completed(id).await;
    });
}

/// Suspects wait for each other only as long as nothing is certain.
#[test]
fn everything_runs_again_after_a_while() {
    run(async {
        let (root, server) = (new_root(), TestServer::start().await);
        let engine = Crashable::open(&root).await;
        engine.update_settings(SettingsPatch { max_concurrent: Some(3), ..SettingsPatch::default() }).await;
        let mut ids = Vec::new();
        for name in ["a", "b", "c"] {
            let file = slow(&server, name);
            file.update(|resource| resource.throttle = 20 * KB);
            ids.push(engine.add(request(file.url(), |_| {})).await);
        }
        for id in &ids {
            wait_on(&engine.engine, *id, "a start", |info| info.state == DownloadState::Downloading).await;
        }
        engine.crash().await;
        let engine = Crashable::open(&root).await;
        for id in &ids {
            wait_on(&engine.engine, *id, "a start", |info| info.state == DownloadState::Downloading).await;
        }
        assert!(ids.iter().all(|id| engine.engine.get(*id).unwrap().state == DownloadState::Downloading));
        engine.crash().await;
    });
}

/// Phones close apps whenever they like, and some people never leave one open for long.
#[test]
fn neither_is_what_gets_further_every_time() {
    run(async {
        let (root, server) = (new_root(), TestServer::start().await);
        let file = slow(&server, "a");
        file.update(|resource| {
            *resource = Resource::new(content_for("/a.bin", 40 * MB)).throttle(500 * KB);
        });
        let open = || {
            let mut config = config(&root);
            config.timing.trial = Duration::from_secs(600);
            Crashable::open_with(config)
        };
        let engine = open().await;
        let id = engine.add(request(file.url(), |_| {})).await;
        engine.crash().await;
        let state = root.join(format!("state/downloads/{id}.json"));
        let starts = || {
            let record = serde_json::from_slice(&fs::read(&state).ok()?).ok();
            record.and_then(|record: serde_json::Value| record["starts"].as_u64())
        };
        for _ in 0..4 {
            let engine = open().await;
            assert_ne!(engine.engine.get(id).unwrap().state, DownloadState::Paused);
            eventually("a new start", || starts().is_some_and(|starts| starts > 0)).await;
            eventually("some progress", || starts() == Some(0)).await;
            engine.crash().await;
        }
    });
}
