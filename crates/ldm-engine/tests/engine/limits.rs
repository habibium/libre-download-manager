use std::time::{Duration, Instant};

use ldm_testserver::{Resource, content_for};
use tokio::time::sleep;

use crate::support::*;

#[track_caller]
fn assert_takes(start: Instant, seconds: f64) {
    let elapsed = start.elapsed().as_secs_f64();
    // Nobody waits after the last piece of each connection, so small files are a little faster.
    assert!((seconds * 0.8..seconds * 1.2).contains(&elapsed), "took {elapsed:.2} s instead of {seconds} s");
}

#[test]
fn global_limit() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.speed_limit = Some(2 * MB))).await;
        let file = t.server.file("/a.bin", 8 * MB);
        let start = Instant::now();
        let id = t.add(file.url()).await;
        t.delivers(id, file.content()).await;
        assert_takes(start, 4.0);
    });
}

#[test]
fn the_global_limit_is_shared() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.speed_limit = Some(3 * MB))).await;
        let files = [t.server.file("/a.bin", 6 * MB), t.server.file("/b.bin", 6 * MB)];
        let start = Instant::now();
        let ids = [t.add(files[0].url()).await, t.add(files[1].url()).await];
        sleep(Duration::from_secs(2)).await;
        let [a, b] = ids.map(|id| t.get(id).downloaded as f64);
        assert!(a.max(b) < a.min(b) * 2.0, "unfair: {a} and {b}");
        for (id, file) in ids.iter().zip(&files) {
            t.delivers(*id, file.content()).await;
        }
        assert_takes(start, 4.0);
    });
}

#[test]
fn limit_of_one_download() {
    run_timed(async || {
        let t = Fixture::new().await;
        let (slow, fast) = (t.server.file("/slow.bin", 4 * MB), t.server.file("/fast.bin", 20 * MB));
        let start = Instant::now();
        let slow_id = t.add_request(request(slow.url(), |r| r.speed_limit = MB)).await;
        let fast_id = t.add(fast.url()).await;
        t.delivers(fast_id, fast.content()).await;
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(t.get(slow_id).speed_limit, MB);
        t.delivers(slow_id, slow.content()).await;
        assert_takes(start, 4.0);
    });
}

#[test]
fn the_lower_of_both_limits_counts() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.speed_limit = Some(MB))).await;
        let file = t.server.file("/a.bin", 3 * MB);
        let start = Instant::now();
        let id = t.add_request(request(file.url(), |r| r.speed_limit = 10 * MB)).await;
        t.delivers(id, file.content()).await;
        assert_takes(start, 3.0);
    });
}

#[test]
fn changing_a_limit_while_running() {
    run_timed(async || {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 100 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        file.update(|resource| resource.throttle = 0);

        for limit in [MB, 4 * MB] {
            let info = t.engine.set_speed_limit(id, limit).await.unwrap();
            assert_eq!(info.speed_limit, limit);
            sleep(Duration::from_millis(500)).await;
            let (start, before) = (Instant::now(), t.get(id).downloaded);
            sleep(Duration::from_secs(3)).await;
            let rate = (t.get(id).downloaded - before) as f64 / start.elapsed().as_secs_f64() / limit as f64;
            // A little wider than elsewhere, because the sample may end in the middle of a chunk.
            // Windows machines with a slow disk do not reach it.
            let least = if cfg!(windows) { 0.3 } else { 0.8 };
            assert!((least..1.2).contains(&rate), "{rate:.2} times the limit of {limit}");
        }

        let lifted = Instant::now();
        t.engine.set_speed_limit(id, 0).await.unwrap();
        t.delivers(id, content).await;
        assert!(lifted.elapsed() < Duration::from_secs(6), "{:?}", lifted.elapsed());
    });
}

#[test]
fn lifting_the_global_limit() {
    run_timed(async || {
        // So low that a waiting connection would sleep for a long time.
        let t = Fixture::with(patch(|s| s.speed_limit = Some(20 * KB))).await;
        let file = t.server.file("/a.bin", 20 * MB);
        let id = t.add(file.url()).await;
        sleep(Duration::from_secs(1)).await;
        let slow = t.get(id).downloaded;
        assert!(slow < 200 * KB, "{slow} bytes in the first second");
        let lifted = Instant::now();
        t.engine.update_settings(patch(|s| s.speed_limit = Some(0))).await.unwrap();
        t.delivers(id, file.content()).await;
        assert!(lifted.elapsed() < Duration::from_secs(4), "{:?}", lifted.elapsed());
    });
}

#[test]
fn pausing_does_not_wait_for_the_limiter() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.speed_limit = Some(KB))).await;
        let id = t.add(t.server.file("/a.bin", 20 * MB).url()).await;
        sleep(Duration::from_millis(500)).await;
        let start = Instant::now();
        t.engine.pause(id).await.unwrap();
        assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    });
}

/// A connection held back by the limiter must not be taken for a stalled one.
#[test]
fn a_low_limit_is_not_a_stall() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let file = t.server.file("/a.bin", 8 * MB);
        let id = t.add_request(request(file.url(), |r| r.speed_limit = 100 * KB)).await;
        sleep(Duration::from_secs(5)).await;
        assert!(file.hits().len() <= 5, "{} requests", file.hits().len());
        t.engine.set_speed_limit(id, 0).await.unwrap();
        t.delivers(id, file.content()).await;
    });
}
