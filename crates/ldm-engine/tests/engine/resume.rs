use std::fs;
use std::time::Duration;

use ldm_engine::Engine;
use ldm_engine::types::DownloadState;
use ldm_testserver::{Ranges, Resource, TestServer, content_for};
use tokio::time::sleep;

use crate::support::*;

#[test]
fn pause_and_resume_continue_where_they_stopped() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        for step in 1..=3 {
            let seen = t.progress(id, step * 2 * MB).await.downloaded;
            let paused = t.engine.pause(id).await.unwrap();
            assert_eq!((paused.state, paused.connections, paused.speed), (DownloadState::Paused, 0, 0));
            assert!(paused.downloaded >= seen, "went back from {seen} to {}", paused.downloaded);
            eventually("closed connections", || file.active() == 0).await;
            sleep(Duration::from_millis(50)).await;
            let sent = file.sent();
            sleep(Duration::from_millis(200)).await;
            assert_eq!(file.sent(), sent);
            assert_eq!(t.get(id).state, DownloadState::Paused);
            t.engine.resume(id).await.unwrap();
        }
        file.update(|resource| resource.throttle = FAST);
        t.delivers(id, content).await;
        assert_eq!(t.files(), ["a.bin"]);
        assert_little_waste(&file, 3 * MB);
    });
}

#[test]
fn shutdown_and_reopen_continue() {
    run(async {
        let mut t = Fixture::with(patch(|s| {
            s.connections = Some(4);
            s.max_concurrent = Some(1);
        }))
        .await;
        let content = content_for("/running.bin", 12 * MB);
        let file = t.server.mount("/running.bin", Resource::new(content).throttle(MB));
        let queued_file = t.server.file("/queued.bin", MB);
        let paused_file = t.server.file("/paused.bin", MB);
        let running = t.add(file.url()).await;
        let queued = t.add(queued_file.url()).await;
        let paused = t.add_request(request(paused_file.url(), |r| r.start_paused = true)).await;
        let seen = t.progress(running, 5 * MB).await.downloaded;
        t.restart().await;

        assert_eq!(t.engine.list().iter().map(|info| info.id).collect::<Vec<_>>(), [running, queued, paused]);
        assert!(t.get(running).downloaded >= seen);
        file.update(|resource| resource.throttle = FAST);
        t.delivers(running, content).await;
        assert_little_waste(&file, 2 * MB);
        t.delivers(queued, queued_file.content()).await;
        assert_eq!(t.get(paused).state, DownloadState::Paused);
        assert!(paused_file.hits().is_empty());
        t.engine.resume(paused).await.unwrap();
        t.delivers(paused, paused_file.content()).await;
    });
}

/// Other clones may still be around, such as in a user interface.
#[test]
fn after_a_shutdown_the_state_can_be_opened_again() {
    run(async {
        let t = Fixture::new().await;
        t.engine.shutdown().await;
        Engine::open(config(t.root())).await.unwrap();
    });
}

#[test]
fn a_killed_engine_continues() {
    run(async {
        let root = new_root();
        fs::create_dir(root.join("downloads")).unwrap();
        let server = TestServer::start().await;
        let content = content_for("/a.bin", 16 * MB);
        let file = server.mount("/a.bin", Resource::new(content).throttle(500 * KB));

        let first = Crashable::open(&root).await;
        first.update_settings(patch(|s| s.connections = Some(4))).await;
        let id = first.add(request(file.url(), |_| {})).await;
        wait_on(&first.engine, id, "progress", |info| info.downloaded >= 9 * MB).await;
        first.crash().await;
        eventually("closed connections", || file.active() == 0).await;

        file.update(|resource| resource.throttle = FAST);
        let engine = Engine::open(config(&root)).await.unwrap();
        assert_eq!(engine.list().len(), 1);
        let info = completed(&engine, id).await;
        content.assert_file(&info.path());
        assert_eq!(files_in(&root.join("downloads")), ["a.bin"]);
        // The state is saved every two seconds, and in these this server sends 4 MB.
        assert_little_waste(&file, 6 * MB);
    });
}

#[test]
fn dropping_the_engine_stops_it() {
    run(async {
        let mut t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 4 * MB).await;
        t.drop_engine();
        eventually("closed connections", || file.active() == 0).await;

        file.update(|resource| resource.throttle = FAST);
        t.reopen().await;
        t.delivers(id, content).await;
        assert_eq!(t.files(), ["a.bin"]);
        assert_little_waste(&file, 5 * MB);
    });
}

#[test]
fn finished_downloads_survive_a_reopen() {
    run(async {
        let mut t = Fixture::with(patch(|s| s.max_retries = Some(1))).await;
        let good = t.add(t.server.file("/good.bin", MB).url()).await;
        let bad = t.add(t.server.url("/missing.bin")).await;
        t.completed(good).await;
        t.failed(bad).await;
        let before = t.engine.list();
        t.restart().await;
        assert_eq!(t.engine.list(), before);
        assert!(!t.engine.is_busy());
    });
}

#[test]
fn settings_survive_a_reopen() {
    run(async {
        let mut t = Fixture::new().await;
        let folder = t.root().join("elsewhere");
        let changed = t
            .engine
            .update_settings(patch(|s| {
                s.download_dir = Some(folder.clone());
                s.connections = Some(5);
                s.speed_limit = Some(123_456);
            }))
            .await
            .unwrap();
        assert_eq!((&changed.download_dir, changed.connections, changed.speed_limit), (&folder, 5, 123_456));
        assert_eq!(t.engine.settings(), changed);
        t.restart().await;
        assert_eq!(t.engine.settings(), changed);
    });
}

#[test]
fn damaged_state_files_do_not_prevent_a_start() {
    run(async {
        let mut t = Fixture::new().await;
        let file = t.server.mount("/a.bin", Resource::new(content_for("/a.bin", 8 * MB)).throttle(500 * KB));
        let id = t.add(file.url()).await;
        t.progress(id, MB).await;
        t.engine.shutdown().await;
        for (index, path) in tree(&t.state_dir()).into_iter().enumerate() {
            // Zero-filled and empty files are what a power failure leaves behind.
            fs::write(path, if index % 2 == 0 { vec![0; 100] } else { Vec::new() }).unwrap();
        }
        t.drop_engine();
        t.reopen().await;
        let next = t.server.file("/b.bin", MB);
        let id = t.add(next.url()).await;
        t.delivers(id, next.content()).await;
    });
}

#[test]
fn a_vanished_partial_file_is_fetched_again() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 8 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        t.engine.pause(id).await.unwrap();
        for path in tree(&t.downloads()) {
            fs::remove_file(path).unwrap();
        }
        file.update(|resource| resource.throttle = 0);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
    });
}

#[test]
fn a_truncated_partial_file_is_repaired() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(1))).await;
        let content = content_for("/a.bin", 8 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(4 * MB));
        let id = t.add(file.url()).await;
        t.progress(id, 3 * MB).await;
        t.engine.pause(id).await.unwrap();
        for path in tree(&t.downloads()) {
            fs::File::options().write(true).open(path).unwrap().set_len(MB).unwrap();
        }
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
    });
}

#[test]
fn without_range_support_a_resumed_download_starts_over() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 6 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).ranges(Ranges::No).throttle(4 * MB));
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        t.engine.pause(id).await.unwrap();
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        assert_eq!(file.hits().len(), 2);
    });
}

#[test]
fn quick_changes_of_mind() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 10 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(300 * KB));
        let id = t.add(file.url()).await;
        for round in 0..20 {
            t.engine.pause(id).await.unwrap();
            t.engine.resume(id).await.unwrap();
            sleep(Duration::from_millis(round * 5)).await;
        }
        file.update(|resource| resource.throttle = 0);
        t.delivers(id, content).await;
        assert_eq!(t.files(), ["a.bin"]);
        // Sockets close a moment after `pause` returns, but they must not pile up.
        assert!(file.peak_connections() <= 12, "{}", file.peak_connections());
    });
}
