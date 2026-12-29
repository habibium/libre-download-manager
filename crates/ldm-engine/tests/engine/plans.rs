//! Planned starts, the order of the queue, and what happens when everything is done.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ldm_engine::types::{DownloadId, DownloadState, EngineEvent, Priority, QueueMove, TimeWindow, WhenDone};
use ldm_engine::{Clock, Engine, EngineConfig, PlanTiming, SystemClock};
use ldm_testserver::{Handle, Resource, content_for};
use tokio::time::sleep;

use crate::support::*;

fn slow_file(t: &Fixture, name: &str) -> Handle {
    let path = format!("/{name}.bin");
    t.server.mount(&path, Resource::new(content_for(&path, 4 * MB)).throttle(200 * KB))
}

#[test]
fn a_start_at_a_certain_time() {
    run(async {
        let watch = Watch::at(MONDAY + 20 * HOUR);
        let mut t = Fixture::at(&watch, Default::default()).await;
        let file = t.server.file("/a.bin", MB);
        let at = MONDAY + 26 * HOUR;
        let id = t.add_request(request(file.url(), |r| r.start_at = Some(at))).await;
        let info = t.get(id);
        assert_eq!((info.state, info.start_at), (DownloadState::Queued, Some(at)));
        assert_eq!(info.text.status, "Starts at 02:00");
        assert!(t.engine.is_busy());

        t.restart().await;
        assert_eq!(t.get(id).start_at, Some(at));
        let info = t.engine.set_start_at(id, Some(MONDAY + 74 * HOUR)).await.unwrap();
        assert_eq!(info.text.status, "Starts on Thursday at 02:00");
        let info = t.engine.set_start_at(id, Some(MONDAY + 50 * 24 * HOUR)).await.unwrap();
        assert_eq!(info.text.status, "Starts on 24 February at 00:00");
        t.engine.set_start_at(id, Some(at)).await.unwrap();
        sleep(Duration::from_millis(200)).await;
        assert!(file.hits().is_empty());

        // The computer has slept through it.
        watch.set(at + 3 * HOUR);
        let info = t.delivers(id, file.content()).await;
        assert_eq!(info.start_at, None);
        assert!(t.engine.set_start_at(id, Some(at + 9 * HOUR)).await.is_err(), "it is finished");
        assert!(t.engine.set_start_at(id, None).await.is_err());
    });
}

#[test]
fn resuming_starts_at_once() {
    run(async {
        let watch = Watch::at(MONDAY);
        let t = Fixture::at(&watch, Default::default()).await;
        let file = t.server.file("/a.bin", MB);
        let later = |r: &mut ldm_engine::types::AddRequest| r.start_at = Some(MONDAY + HOUR);
        let id = t.add_request(request(file.url(), later)).await;
        assert_eq!(t.engine.resume(id).await.unwrap().start_at, None);
        t.delivers(id, file.content()).await;

        // Paused together with others, it keeps its time.
        let id = t.add_request(request(file.url(), later)).await;
        t.engine.pause_all().await.unwrap();
        assert_eq!((t.get(id).state, t.get(id).start_at), (DownloadState::Paused, None));
        t.engine.resume_all().await.unwrap();
        assert_eq!(t.get(id).start_at, Some(MONDAY + HOUR));
        // `None` is as soon as possible.
        t.engine.set_start_at(id, None).await.unwrap();
        t.delivers(id, file.content()).await;
        // As are times that have passed.
        let id = t.add_request(request(file.url(), |r| r.start_at = Some(MONDAY - 5))).await;
        t.delivers(id, file.content()).await;
        let far = request(file.url(), |r| r.start_at = Some(MONDAY * 1000));
        assert!(t.engine.add(far).await.is_err());
    });
}

#[test]
fn a_time_for_what_runs_or_is_paused() {
    run(async {
        let watch = Watch::at(MONDAY);
        let t = Fixture::at(&watch, Default::default()).await;
        let file = slow_file(&t, "a");
        let id = t.add(file.url()).await;
        let before = t.progress(id, 300 * KB).await.downloaded;
        let info = t.engine.set_start_at(id, Some(MONDAY + HOUR)).await.unwrap();
        assert_eq!((info.state, info.text.status.as_str()), (DownloadState::Queued, "Starts at 01:00"));
        assert!(info.downloaded >= before);
        t.engine.pause(id).await.unwrap();
        let info = t.engine.set_start_at(id, Some(MONDAY + 2 * HOUR)).await.unwrap();
        assert_eq!((info.state, info.start_at), (DownloadState::Queued, Some(MONDAY + 2 * HOUR)));
        file.update(|resource| resource.throttle = 0);
        watch.set(MONDAY + 2 * HOUR);
        t.delivers(id, file.content()).await;
        assert_little_waste(&file, MB);
    });
}

#[test]
fn a_time_outside_of_the_hours() {
    run(async {
        let watch = Watch::at(MONDAY);
        let hours = TimeWindow { is_on: true, ..TimeWindow::default() };
        let t = Fixture::at(&watch, patch(|s| s.download_hours = Some(hours))).await;
        let at = |time: u64| move |r: &mut ldm_engine::types::AddRequest| r.start_at = Some(time);
        let id = t.add_request(request(slow_file(&t, "a").url(), at(MONDAY + 3 * HOUR))).await;
        assert_eq!(t.get(id).text.status, "Starts at 03:00");
        // At 12:00, nothing starts. That says so from the beginning.
        let late = t.add_request(request(slow_file(&t, "b").url(), at(MONDAY + 12 * HOUR))).await;
        assert_eq!(t.get(late).text.status, "Starts on Tuesday at 01:00");
        watch.set(MONDAY + 12 * HOUR);
        eventually("the next reason", || t.get(late).text.status == "Waits until 01:00").await;
        assert_eq!(t.get(id).text.status, "Waits until 01:00");
    });
}

#[test]
fn others_go_first_until_then() {
    run(async {
        let watch = Watch::at(MONDAY);
        let t = Fixture::at(&watch, patch(|s| s.max_concurrent = Some(1))).await;
        let planned = request(slow_file(&t, "a").url(), |r| {
            (r.start_at, r.priority) = (Some(MONDAY + HOUR), Priority::High);
        });
        let planned = t.add_request(planned).await;
        let other = t.add(slow_file(&t, "b").url()).await;
        t.state(other, DownloadState::Downloading).await;
        // Then it is worth more.
        watch.set(MONDAY + HOUR);
        t.state(planned, DownloadState::Downloading).await;
        assert_eq!(t.get(other).state, DownloadState::Queued);
    });
}

fn queue(t: &Fixture) -> Vec<DownloadId> {
    t.engine.list().iter().filter(|info| info.state == DownloadState::Queued).map(|info| info.id).collect()
}

#[test]
fn the_order_of_the_queue() {
    run(async {
        let mut t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let first = t.add(slow_file(&t, "first").url()).await;
        t.state(first, DownloadState::Downloading).await;
        let mut ids = Vec::new();
        for name in ["a", "b", "c", "d", "e"] {
            ids.push(t.add(t.server.file(&format!("/{name}.bin"), KB).url()).await);
        }
        let high = request(t.server.file("/high.bin", KB).url(), |r| r.priority = Priority::High);
        let [a, b, c, d, e] = ids[..] else { unreachable!() };
        t.engine.move_in_queue(d, QueueMove::First).await.unwrap(); // d a b c e
        t.engine.move_in_queue(a, QueueMove::Last).await.unwrap(); // d b c e a
        t.engine.move_in_queue(e, QueueMove::Earlier).await.unwrap(); // d b e c a
        t.engine.move_in_queue(b, QueueMove::Later).await.unwrap(); // d e b c a
        t.engine.move_in_queue(d, QueueMove::First).await.unwrap();
        t.engine.move_in_queue(a, QueueMove::Later).await.unwrap();
        assert!(t.engine.move_in_queue(first, QueueMove::First).await.is_err(), "it is running");
        assert!(t.engine.move_in_queue(99, QueueMove::First).await.is_err());
        assert_eq!(queue(&t), [a, b, c, d, e]);
        t.engine.pause(first).await.unwrap();
        t.engine.shutdown().await;
        t.drop_engine();

        // Saved, and only among equals.
        t.reopen().await;
        for id in &ids {
            t.completed(*id).await;
        }
        let high = t.add_request(high).await;
        t.completed(high).await;
        let mut finished = Vec::new();
        for file in t.server.hits() {
            let name = file.request.path.trim_matches('/').trim_end_matches(".bin").to_owned();
            if name.len() == 1 && !finished.contains(&name) {
                finished.push(name);
            }
        }
        // The engine was stopped while the first one was starting, so its hit may be from before.
        assert_eq!(finished, ["d", "e", "b", "c", "a"]);
    });
}

#[test]
fn moving_leaves_other_priorities_alone() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let running = t.add(slow_file(&t, "running").url()).await;
        t.state(running, DownloadState::Downloading).await;
        let normal = t.add(slow_file(&t, "normal").url()).await;
        let low = |r: &mut ldm_engine::types::AddRequest| r.priority = Priority::Low;
        let low = t.add_request(request(slow_file(&t, "low").url(), low)).await;
        t.engine.move_in_queue(low, QueueMove::First).await.unwrap();
        t.engine.pause(running).await.unwrap();
        t.state(normal, DownloadState::Downloading).await;
        assert_eq!(t.get(low).state, DownloadState::Queued);
    });
}

#[test]
fn a_minute_after_the_last_download() {
    run(async {
        let watch = Watch::at(MONDAY);
        let t = Fixture::at(&watch, Default::default()).await;
        let (first, second) = (slow_file(&t, "first"), slow_file(&t, "second"));
        let ids = [t.add(first.url()).await, t.add(second.url()).await];
        let status = t.engine.set_when_done(WhenDone::Sleep);
        assert_eq!((status.when_done, status.when_done_at), (WhenDone::Sleep, None));
        assert_eq!(t.engine.take_when_done(), None);

        first.update(|resource| resource.throttle = 0);
        t.completed(ids[0]).await;
        assert_eq!(t.engine.status().when_done_at, None);
        watch.stop_at(MONDAY + HOUR);
        second.update(|resource| resource.throttle = 0);
        t.completed(ids[1]).await;
        assert_eq!(t.engine.status().when_done_at, Some(MONDAY + HOUR + MINUTE));
        assert!(t.engine.is_busy(), "the engine must not leave before");
        assert_eq!(t.engine.take_when_done(), None);

        watch.stop_at(MONDAY + HOUR + MINUTE);
        let (_, mut events) = t.engine.subscribe();
        assert_eq!(t.engine.take_when_done(), Some(WhenDone::Sleep));
        assert_eq!(events.recv().await.unwrap(), EngineEvent::Status(Default::default()));
        assert_eq!(t.engine.take_when_done(), None);
        assert_eq!(t.engine.status(), Default::default());
        assert!(!t.engine.is_busy());
    });
}

#[test]
fn what_stops_the_countdown() {
    run(async {
        let watch = Watch::at(MONDAY);
        let t = Fixture::at(&watch, Default::default()).await;
        let has_begun = || t.engine.status().when_done_at.is_some();
        // Nothing is there to wait for.
        t.engine.set_when_done(WhenDone::ShutDown);
        assert!(has_begun());
        // Another download, whatever becomes of it.
        let file = slow_file(&t, "a");
        let id = t.add(file.url()).await;
        assert!(!has_begun());
        assert_eq!(t.engine.status().when_done, WhenDone::ShutDown);
        // Whoever pauses wants to go on.
        t.engine.pause(id).await.unwrap();
        assert!(!has_begun());
        t.engine.resume(id).await.unwrap();
        t.engine.cancel(id).await.unwrap();
        assert!(has_begun());
        t.engine.resume(id).await.unwrap();
        assert!(!has_begun());
        // One that is paused does not hold up the others.
        t.engine.pause(id).await.unwrap();
        let other = t.add(t.server.file("/b.bin", KB).url()).await;
        t.completed(other).await;
        assert!(has_begun());
        // A plan for later does.
        t.engine.set_start_at(id, Some(MONDAY + HOUR)).await.unwrap();
        assert!(!has_begun());
        t.engine.remove(id, false).await.unwrap();
        assert!(has_begun());
        assert_eq!(t.engine.set_when_done(WhenDone::Nothing), Default::default());
        assert!(!has_begun());
    });
}

/// Nobody wants to see the computer turn off right after opening it.
#[test]
fn sleeping_through_the_countdown() {
    run(async {
        let watch = Watch::at(MONDAY);
        let t = Fixture::at(&watch, Default::default()).await;
        t.engine.set_when_done(WhenDone::ShutDown);
        watch.set(MONDAY + 8 * HOUR);
        eventually("the end", || t.engine.status() == Default::default()).await;
        assert_eq!(t.engine.take_when_done(), None);

        // A clock that is set back does not make it last longer.
        t.engine.set_when_done(WhenDone::ShutDown);
        watch.stop_at(MONDAY);
        eventually("the change", || t.engine.status().when_done_at == Some(MONDAY + MINUTE)).await;
    });
}

#[derive(Debug, Default)]
struct Counting(AtomicUsize);

impl Clock for Counting {
    fn now(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed);
        SystemClock.now()
    }

    fn offset(&self, _: u64) -> i64 {
        0
    }
}

/// Until a client has asked what to do, there is nothing to do.
#[test]
fn the_end_of_the_countdown_is_no_reason_to_hurry() {
    run(async {
        let clock = Arc::new(Counting::default());
        let plan_timing = PlanTiming { countdown: Duration::from_secs(1), ..PlanTiming::default() };
        let config = EngineConfig { clock: clock.clone(), plan_timing, ..config(&new_root()) };
        let engine = Engine::open(config).await.unwrap();
        engine.set_when_done(WhenDone::Sleep);
        sleep(Duration::from_millis(2100)).await;
        let before = clock.0.load(Ordering::Relaxed);
        sleep(Duration::from_secs(1)).await;
        let rounds = clock.0.load(Ordering::Relaxed) - before;
        assert!(rounds < 50, "{rounds} rounds in a second");
        assert_eq!(engine.take_when_done(), Some(WhenDone::Sleep));
    });
}
