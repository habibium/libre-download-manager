use std::time::{Duration, Instant};

use ldm_engine::types::{DownloadInfo, DownloadState, EngineEvent, Settings};
use ldm_testserver::{Resource, content_for};
use tokio::sync::broadcast::Receiver;
use tokio::time::{sleep, timeout};

use crate::support::*;

async fn next(events: &mut Receiver<EngineEvent>) -> EngineEvent {
    timeout(Duration::from_secs(20), events.recv()).await.expect("no event").unwrap()
}

/// Everything up to the first event in a final state.
async fn until_finished(events: &mut Receiver<EngineEvent>) -> Vec<(Instant, DownloadInfo)> {
    let mut seen = Vec::new();
    loop {
        if let EngineEvent::Added(info) | EngineEvent::Updated(info) = next(events).await {
            let finished = info.state.is_finished();
            seen.push((Instant::now(), info));
            if finished {
                return seen;
            }
        }
    }
}

#[test]
fn a_download_from_start_to_end() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let (snapshot, mut events) = t.engine.subscribe();
        assert!(snapshot.downloads.is_empty());
        assert_eq!(snapshot.settings, t.engine.settings());

        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        let seen = until_finished(&mut events).await;
        assert!(seen.iter().all(|(_, info)| info.id == id));

        let (_, last) = seen.last().unwrap();
        assert_eq!((last.state, last.downloaded), (DownloadState::Completed, content.size));
        assert_eq!(*last, t.get(id));
        content.assert_file(&last.path());

        let mut states: Vec<_> = seen.iter().map(|(_, info)| info.state).collect();
        states.dedup();
        assert_eq!(states[states.len() - 2..], [DownloadState::Downloading, DownloadState::Completed]);
        assert!(states.len() <= 4, "{states:?}");
        for pair in seen.windows(2) {
            assert!(pair[0].1.downloaded <= pair[1].1.downloaded, "progress went back");
        }

        // About 3 s of transfer. The state, the name and the size may change in between.
        let progress: Vec<_> =
            seen.iter().filter(|(_, info)| info.state == DownloadState::Downloading).collect();
        let seconds = (progress.last().unwrap().0 - progress[0].0).as_secs_f64();
        let count = progress.len() as f64;
        assert!(count <= seconds * 4.0 + 4.0, "{count} events in {seconds:.1} s");
        assert!(count >= seconds * 2.0, "{count} events in {seconds:.1} s");
        for second in 0..seconds as u64 {
            let start = progress[0].0 + Duration::from_secs(second);
            let window = start..start + Duration::from_secs(1);
            let count = progress.iter().filter(|(at, _)| window.contains(at)).count();
            assert!(count <= 7, "{count} events within a second");
        }

        assert!(timeout(Duration::from_millis(600), events.recv()).await.is_err(), "event after the end");
    });
}

#[test]
fn speed_and_remaining_time_are_plausible() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 20 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 8 * MB).await;
        let info = t.get(id);
        let speed = info.speed as f64 / (4 * MB) as f64;
        assert!((0.7..1.3).contains(&speed), "{speed:.2} of the real speed");
        let eta = info.eta_seconds.unwrap();
        assert!((1..=5).contains(&eta), "{eta} s");
        assert_eq!(info.connections, 4);
        for text in [&info.text.status, &info.text.size, &info.text.speed, &info.text.eta, &info.text.summary]
        {
            assert!(!text.is_empty(), "{:?}", info.text);
        }
    });
}

#[test]
fn a_late_subscriber_gets_everything() {
    run(async {
        let t = Fixture::new().await;
        let done = t.add(t.server.file("/a.bin", MB).url()).await;
        t.completed(done).await;
        let slow = Resource::new(content_for("/b.bin", 8 * MB)).throttle(100 * KB);
        let running = t.add(t.server.mount("/b.bin", slow).url()).await;
        t.state(running, DownloadState::Downloading).await;

        let (snapshot, mut events) = t.engine.subscribe();
        assert_eq!(snapshot.downloads.iter().map(|info| info.id).collect::<Vec<_>>(), [done, running]);
        assert_eq!(snapshot.downloads[0], t.get(done));
        t.engine.pause(running).await.unwrap();
        loop {
            if let EngineEvent::Updated(info) = next(&mut events).await
                && info.state == DownloadState::Paused
            {
                assert_eq!(info.id, running);
                break;
            }
        }
        t.engine.remove(done, false).await.unwrap();
        assert_eq!(next(&mut events).await, EngineEvent::Removed(done));
    });
}

#[test]
fn settings_changes() {
    run(async {
        let t = Fixture::new().await;
        let (_, mut events) = t.engine.subscribe();
        let changed = t.engine.update_settings(patch(|s| s.max_concurrent = Some(7))).await.unwrap();
        assert_eq!(changed.max_concurrent, 7);
        assert_eq!(next(&mut events).await, EngineEvent::Settings(changed));
    });
}

#[test]
fn settings_stay_within_their_limits() {
    run(async {
        let t = Fixture::new().await;
        for value in [0, 1_000_000] {
            let patches = [
                patch(|s| s.connections = Some(value)),
                patch(|s| s.max_concurrent = Some(value)),
                patch(|s| s.max_retries = Some(value)),
            ];
            for patch in patches {
                // Refusing and clamping are both fine.
                let _ = t.engine.update_settings(patch).await;
                let settings = t.engine.settings();
                assert!((1..=Settings::MAX_CONNECTIONS).contains(&settings.connections));
                assert!((1..=Settings::MAX_CONCURRENT).contains(&settings.max_concurrent));
                assert!(settings.max_retries <= Settings::MAX_RETRIES);
            }
        }
        let _ = t.engine.update_settings(patch(|s| s.download_dir = Some("relative".into()))).await;
        assert!(t.engine.settings().download_dir.is_absolute());
        let file = t.server.file("/a.bin", 8 * MB);
        let id = t.add_request(request(file.url(), |r| r.connections = Some(100_000))).await;
        t.delivers(id, file.content()).await;
        assert!(file.peak_connections() <= Settings::MAX_CONNECTIONS as usize);
    });
}

#[test]
fn defaults() {
    run(async {
        let t = Fixture::new().await;
        let expected = Settings { download_dir: t.downloads(), ..Settings::default() };
        assert_eq!(t.engine.settings(), expected);
    });
}

#[test]
fn busy_means_running_or_queued() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        assert!(!t.engine.is_busy());
        let slow = Resource::new(content_for("/a.bin", 8 * MB)).throttle(100 * KB);
        let file = t.server.mount("/a.bin", slow);
        let running = t.add(file.url()).await;
        assert!(t.engine.is_busy());
        let queued = t.add(file.url()).await;
        t.engine.cancel(running).await.unwrap();
        assert!(t.engine.is_busy());
        t.engine.pause(queued).await.unwrap();
        assert!(!t.engine.is_busy());
    });
}

#[test]
fn shutdown_stops_all_transfers() {
    run(async {
        let t = Fixture::new().await;
        let slow = Resource::new(content_for("/a.bin", 8 * MB)).throttle(100 * KB);
        let file = t.server.mount("/a.bin", slow);
        let id = t.add(file.url()).await;
        t.state(id, DownloadState::Downloading).await;
        timeout(Duration::from_secs(5), t.engine.shutdown()).await.expect("shutdown hangs");
        eventually("closed connections", || file.active() == 0).await;
        // The server may still read requests from connections that are closed by now.
        sleep(Duration::from_millis(200)).await;
        let requests = file.hits().len();
        sleep(Duration::from_millis(500)).await;
        assert_eq!(file.hits().len(), requests);
    });
}
