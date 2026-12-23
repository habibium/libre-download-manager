use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ldm_engine::types::DownloadState;
use ldm_testserver::{Overload, Resource, Times, content_for};
use tokio::time::sleep;

use crate::support::*;

#[test]
fn dropped_connections_cost_nothing_but_time() {
    run(async {
        // Far fewer retries than drops: progress has to reset the count.
        let t = Fixture::with(patch(|s| {
            s.connections = Some(4);
            s.max_retries = Some(3);
        }))
        .await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).drop_after(500 * KB, u32::MAX));
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert!(file.hits().len() >= 24);
        assert_little_waste(&file, 3 * MB);
    });
}

#[test]
fn a_reset_in_the_middle() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        for bytes in [3, 6] {
            t.progress(id, bytes * MB).await;
            file.cut_connections();
        }
        t.delivers(id, content).await;
        assert_little_waste(&file, 4 * MB);
    });
}

#[test]
fn busy_servers() {
    run(async {
        let t = Fixture::new().await;
        for status in [500, 502, 503, 504, 429] {
            let path = format!("/{status}.bin");
            let content = content_for(&path, 100 * KB);
            let file = t.server.mount(&path, Resource::new(content).fail(status, 2));
            let id = t.add(file.url()).await;
            t.delivers(id, content).await;
            assert_eq!(file.hits().len(), 3, "{status}");
        }
    });
}

#[test]
fn retry_after_is_respected() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 100 * KB);
        let file = t.server.mount("/a.bin", Resource::new(content).fail_with_retry_after(503, 2, 1));
        let id = t.add(file.url()).await;
        let waiting = t.state(id, DownloadState::Retrying).await;
        assert!(waiting.error.is_some() || waiting.text.status.contains("503"), "{waiting:#?}");
        t.delivers(id, content).await;
        let hits = file.hits();
        let pause = hits[1].started - hits[0].started;
        assert!((Duration::from_millis(1900)..Duration::from_secs(5)).contains(&pause), "{pause:?}");
    });
}

#[test]
fn servers_that_hang_up_without_an_answer() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 100 * KB);
        let file = t.server.mount("/a.bin", Resource::new(content).hang_up(2));
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert_eq!(file.hits().len(), 3);
    });
}

/// A hiccup on some connections must not cost speed for the rest of the download.
#[test]
fn all_connections_come_back_after_a_short_disturbance() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.connections = Some(6))).await;
        let content = content_for("/a.bin", 60 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(500 * KB));
        let id = t.add(file.url()).await;
        t.wait(id, "6 connections", |info| info.connections == 6).await;
        // Five of the six break, and three of the attempts to replace them fail.
        let hang_up = Times::exactly(3);
        file.update(|resource| resource.hang_up = Some(hang_up.clone()));
        file.close_connections(5);
        eventually("the disturbance", || hang_up.left() == 0).await;
        let start = Instant::now();
        while t.get(id).connections < 6 {
            // Ten times the longest pause between attempts.
            assert!(start.elapsed() < Duration::from_secs(5), "stuck at {}", t.get(id).connections);
            sleep(Duration::from_millis(10)).await;
        }
    });
}

#[test]
fn waiting_for_an_answer_can_be_interrupted() {
    run_timed(async || {
        let t = Fixture::new().await;
        let resource = Resource::new(content_for("/a.bin", MB)).delay(Duration::from_secs(60));
        let file = t.server.mount("/a.bin", resource);
        let busy = Resource::new(content_for("/b.bin", MB)).fail_with_retry_after(503, 60, u32::MAX);
        let busy = t.server.mount("/b.bin", busy);
        let connecting = t.add(file.url()).await;
        let retrying = t.add(busy.url()).await;
        eventually("the request", || file.active() == 1).await;
        t.state(retrying, DownloadState::Retrying).await;
        let start = Instant::now();
        for id in [connecting, retrying] {
            t.engine.pause(id).await.unwrap();
            t.engine.resume(id).await.unwrap();
        }
        t.engine.cancel(connecting).await.unwrap();
        t.engine.shutdown().await;
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    });
}

#[test]
fn stalled_connections_are_replaced() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(4 * MB).stall_after(500 * KB, 3));
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert_little_waste(&file, 3 * MB);
    });
}

#[test]
fn a_single_stalled_connection_is_replaced() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(1))).await;
        let content = content_for("/a.bin", 3 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).stall_after(MB, 1));
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert_eq!(file.hits().len(), 2);
    });
}

#[test]
fn permanent_errors_fail_at_once() {
    run(async {
        let t = Fixture::new().await;
        for status in [400, 401, 403, 404, 410] {
            let path = format!("/{status}.bin");
            let file = t.server.mount(&path, Resource::new(content_for(&path, MB)).fail(status, u32::MAX));
            let id = t.add(file.url()).await;
            let info = t.failed(id).await;
            let error = info.error.unwrap();
            assert!(error.contains(&status.to_string()), "{status}: {error}");
            assert!(info.text.status.contains(&error), "{}", info.text.status);
            assert_eq!(file.hits().len(), 1, "{status}");
        }
        assert!(t.files().is_empty(), "{:?}", t.files());
    });
}

#[test]
fn exhausted_retries_fail_and_resume_continues() {
    run(async {
        let t = Fixture::with(patch(|s| {
            s.connections = Some(4);
            s.max_retries = Some(2);
        }))
        .await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        let seen = t.progress(id, 6 * MB).await.downloaded;
        t.server.set_offline(true);
        let info = t.failed(id).await;
        assert!(info.downloaded >= seen);
        assert!(!t.engine.is_busy());

        t.server.set_offline(false);
        file.update(|resource| resource.throttle = FAST);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        assert_little_waste(&file, 2 * MB);
    });
}

#[test]
fn an_error_in_the_middle_keeps_the_data() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 6 * MB).await;
        // As with a download link that expires.
        file.update(|resource| *resource = resource.clone().fail(403, u32::MAX));
        file.cut_connections();
        let info = t.failed(id).await;
        assert!(info.error.unwrap().contains("403"));

        file.update(|resource| {
            resource.failure = None;
            resource.throttle = FAST;
        });
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        assert_little_waste(&file, 2 * MB);
    });
}

#[test]
fn nobody_listens() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_retries = Some(1))).await;
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let id = t.add(format!("http://127.0.0.1:{port}/a.bin")).await;
        let info = t.failed(id).await;
        assert_eq!((info.downloaded, info.resumable), (0, None));
        assert!(t.files().is_empty());
    });
}

#[test]
fn servers_that_limit_connections() {
    run(async {
        for overload in [Overload::Unavailable, Overload::Close] {
            let t = Fixture::with(patch(|s| {
                s.connections = Some(8);
                s.max_retries = Some(3);
            }))
            .await;
            let content = content_for("/a.bin", 12 * MB);
            let file = t
                .server
                .mount("/a.bin", Resource::new(content).max_connections(2, overload).throttle(3 * MB));
            let id = t.add(file.url()).await;
            t.delivers(id, content).await;
            assert!(file.peak_connections() <= 8);
            assert!(file.hits().len() < 100, "{overload:?}: {} requests", file.hits().len());
            assert_little_waste(&file, 2 * MB);
        }
    });
}

#[test]
fn only_one_connection_allowed() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_retries = Some(3))).await;
        let content = content_for("/a.bin", 8 * MB);
        let resource = Resource::new(content).max_connections(1, Overload::Unavailable).throttle(4 * MB);
        let file = t.server.mount("/a.bin", resource);
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert_little_waste(&file, 2 * MB);
    });
}

/// Some servers refuse only further connections, and for good.
#[test]
fn additional_connections_that_are_forbidden() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let requests = AtomicUsize::new(0);
        let resource = Resource::new(content).throttle(6 * MB).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) > 0 {
                *resource = resource.clone().fail(403, 1);
            }
        });
        let file = t.server.mount("/a.bin", resource);
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
    });
}
