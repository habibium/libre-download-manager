//! How many connections there are, and what becomes of slow and silent ones.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use ldm_engine::types::AddRequest;
use ldm_engine::{Engine, EngineConfig, Timing};
use ldm_testserver::{Resource, TestServer, content_for};

use crate::support::*;

#[test]
fn no_more_connections_than_are_of_use() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.connections = Some(32))).await;
        let content = content_for("/a.bin", 60 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).bandwidth(8 * MB));
        let start = Instant::now();
        let id = t.add(file.url()).await;
        t.progress(id, 30 * MB).await;
        assert!(t.get(id).connections <= 5, "{} connections", t.get(id).connections);
        t.delivers(id, content).await;
        assert!(file.peak_connections() <= 9, "{} connections at most", file.peak_connections());
        assert!(file.hits().len() < 30, "{} requests", file.hits().len());
        let elapsed = start.elapsed().as_secs_f64();
        assert!(elapsed < 7.5 * 1.2, "took {elapsed} s instead of 7.5 s");
    });
}

#[test]
fn as_many_connections_as_the_server_needs() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.connections = Some(32))).await;
        let content = content_for("/a.bin", 60 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(300 * KB));
        let id = t.add(file.url()).await;
        t.wait(id, "32 connections", |info| info.connections == 32).await;
        assert!(t.get(id).downloaded < 30 * MB);
        assert_eq!(file.peak_connections(), 32);
    });
}

#[test]
fn a_connection_that_falls_silent_near_the_end() {
    run_timed(async || {
        let root = new_root();
        let server = TestServer::start().await;
        // With the patience of the real engine, which gives a silent connection up after 30 s.
        let config = EngineConfig { timing: Timing::default(), ..config(&root) };
        let engine = Engine::open(config).await.unwrap();
        engine.update_settings(patch(|s| s.connections = Some(4))).await.unwrap();
        let content = content_for("/a.bin", 8 * MB);
        let requests = AtomicUsize::new(0);
        let resource = Resource::new(content).throttle(2 * MB).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) == 2 {
                *resource = resource.clone().stall_after(1500 * KB, 1);
            }
        });
        let file = server.mount("/a.bin", resource);
        let start = Instant::now();
        let id = engine.add(AddRequest::new(file.url())).await.unwrap().id;
        content.assert_file(&completed(&engine, id).await.path());
        let elapsed = start.elapsed().as_secs_f64();
        assert!(elapsed < 4.5, "took {elapsed} s instead of 1 s without the silence");
    });
}

/// Nobody divides the little that a slow connection has left at the end.
#[test]
fn the_last_bytes_do_not_wait_for_a_slow_connection() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let requests = AtomicUsize::new(0);
        let resource = Resource::new(content).throttle(3 * MB).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) == 1 {
                resource.throttle = 15 * KB;
            }
        });
        let file = t.server.mount("/a.bin", resource);
        let start = Instant::now();
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert!(start.elapsed().as_secs_f64() < 4.0, "{:?} instead of 1.3 s", start.elapsed());
    });
}
