//! Hours for downloads and for the slow mode, on a watch that the tests set.

use std::sync::Arc;
use std::time::Duration;

use ldm_engine::types::{DownloadState, EngineEvent, SettingsPatch, TimeWindow};
use ldm_testserver::{Handle, Resource, content_for};
use tokio::time::sleep;

use crate::support::*;

/// From 01:00 to 07:00.
const NIGHTS: TimeWindow = TimeWindow { is_on: true, days: TimeWindow::EVERY_DAY, from: 60, to: 7 * 60 };

fn nights() -> SettingsPatch {
    patch(|s| s.download_hours = Some(NIGHTS))
}

fn slow_file(t: &Fixture, name: &str) -> Handle {
    let path = format!("/{name}.bin");
    t.server.mount(&path, Resource::new(content_for(&path, 4 * MB)).throttle(200 * KB))
}

async fn in_the_evening() -> (Arc<Watch>, Fixture) {
    let watch = Watch::at(MONDAY + 20 * HOUR);
    let t = Fixture::at(&watch, nights()).await;
    (watch, t)
}

#[test]
fn downloads_wait_for_their_hours() {
    run(async {
        let (watch, mut t) = in_the_evening().await;
        assert_eq!(t.engine.status().waits_until, Some(MONDAY + 25 * HOUR));
        let file = t.server.file("/a.bin", MB);
        let id = t.add(file.url()).await;
        let info = t.get(id);
        assert_eq!((info.state, info.text.status.as_str()), (DownloadState::Queued, "Waits until 01:00"));
        assert!(t.engine.is_busy(), "the engine has to stay for it");
        assert!(!t.engine.is_running());

        t.restart().await;
        assert_eq!(t.get(id).text.status, "Waits until 01:00");
        sleep(Duration::from_millis(200)).await;
        assert!(file.hits().is_empty());
        watch.set(MONDAY + 25 * HOUR);
        t.delivers(id, file.content()).await;
        assert_eq!(t.engine.status().waits_until, None);
    });
}

#[test]
fn what_runs_goes_back_into_the_queue() {
    run(async {
        let watch = Watch::at(MONDAY + 2 * HOUR);
        let t = Fixture::at(&watch, nights()).await;
        let file = slow_file(&t, "a");
        let id = t.add(file.url()).await;
        let before = t.progress(id, 500 * KB).await.downloaded;
        watch.set(MONDAY + 7 * HOUR);
        let info = t.state(id, DownloadState::Queued).await;
        assert!(info.downloaded >= before, "{info:?}");
        assert_eq!(info.text.status, "Waits until 01:00");
        eventually("closed connections", || file.active() == 0).await;

        file.update(|resource| resource.throttle = FAST);
        watch.set(MONDAY + 25 * HOUR);
        t.delivers(id, file.content()).await;
        assert_little_waste(&file, MB);
    });
}

#[test]
fn whoever_resumes_by_hand_does_not_wait() {
    run(async {
        let (watch, mut t) = in_the_evening().await;
        let (first, second) = (slow_file(&t, "first"), slow_file(&t, "second"));
        let (first, second) = (t.add(first.url()).await, t.add(second.url()).await);
        t.engine.resume(first).await.unwrap();
        t.state(first, DownloadState::Downloading).await;
        assert!(t.engine.resume(first).await.is_err(), "it runs already");
        assert_eq!(t.get(second).state, DownloadState::Queued);

        // Also after a restart, and until the hours come and go.
        t.restart().await;
        t.state(first, DownloadState::Downloading).await;
        watch.set(MONDAY + 26 * HOUR);
        t.state(second, DownloadState::Downloading).await;
        watch.set(MONDAY + 32 * HOUR);
        t.state(first, DownloadState::Queued).await;
        t.state(second, DownloadState::Queued).await;

        // A pause ends it, and all together are not chosen by hand.
        t.engine.pause(first).await.unwrap();
        t.engine.pause(second).await.unwrap();
        t.engine.resume_all().await.unwrap();
        sleep(Duration::from_millis(100)).await;
        assert_eq!(t.get(first).text.status, "Waits until 01:00");
        t.engine.resume(first).await.unwrap();
        t.state(first, DownloadState::Downloading).await;
        t.engine.pause(first).await.unwrap();
        assert_eq!(t.engine.resume(first).await.unwrap().text.status, "Connecting…");
    });
}

#[test]
fn the_hours_change_while_something_waits() {
    run(async {
        let (watch, t) = in_the_evening().await;
        let id = t.add(slow_file(&t, "a").url()).await;
        let later = TimeWindow { from: 21 * 60, ..NIGHTS };
        t.engine.update_settings(patch(|s| s.download_hours = Some(later))).await.unwrap();
        assert_eq!(t.get(id).text.status, "Waits until 21:00");
        // On Wednesdays.
        let rarely = TimeWindow { days: 0b100, ..NIGHTS };
        t.engine.update_settings(patch(|s| s.download_hours = Some(rarely))).await.unwrap();
        assert_eq!(t.get(id).text.status, "Waits until Wednesday at 01:00");
        // The user travels, and it is one in the night.
        t.engine.update_settings(nights()).await.unwrap();
        watch.travel(5 * HOUR as i64);
        t.state(id, DownloadState::Downloading).await;
        watch.travel(0);
        t.state(id, DownloadState::Queued).await;
        let off = TimeWindow { is_on: false, ..NIGHTS };
        t.engine.update_settings(patch(|s| s.download_hours = Some(off))).await.unwrap();
        t.state(id, DownloadState::Downloading).await;
        assert_eq!(t.engine.status(), Default::default());
    });
}

/// At 02:00 it is 03:00.
#[test]
fn summer_time_begins() {
    run(async {
        let watch = Watch::at(MONDAY);
        watch.changes_at(MONDAY + 2 * HOUR, HOUR as i64);
        let half_past_two = TimeWindow { from: 150, ..NIGHTS };
        let t = Fixture::at(&watch, patch(|s| s.download_hours = Some(half_past_two))).await;
        let id = t.add(slow_file(&t, "a").url()).await;
        assert_eq!(t.get(id).text.status, "Waits until 03:00");
        watch.set(MONDAY + 2 * HOUR);
        t.state(id, DownloadState::Downloading).await;
        watch.set(MONDAY + 6 * HOUR);
        assert_eq!(t.state(id, DownloadState::Queued).await.text.status, "Waits until 02:30");
    });
}

#[test]
fn clients_hear_about_it() {
    run(async {
        let (watch, t) = in_the_evening().await;
        let id = t.add(slow_file(&t, "a").url()).await;
        let (snapshot, mut events) = t.engine.subscribe();
        assert_eq!(snapshot.status, t.engine.status());
        assert_eq!(snapshot.status.waits_until, Some(MONDAY + 25 * HOUR));
        watch.set(MONDAY + 26 * HOUR);
        let status = loop {
            if let EngineEvent::Status(status) = events.recv().await.unwrap() {
                break status;
            }
        };
        assert_eq!(status.waits_until, None);
        t.state(id, DownloadState::Downloading).await;
        // The reason for waiting changes, too.
        t.engine.pause(id).await.unwrap();
        watch.set(MONDAY + 31 * HOUR);
        eventually("the end", || t.engine.status().waits_until.is_some()).await;
        t.engine.resume_all().await.unwrap();
        let (_, mut events) = t.engine.subscribe();
        let rarely = TimeWindow { days: 0b1000, ..NIGHTS };
        t.engine.update_settings(patch(|s| s.download_hours = Some(rarely))).await.unwrap();
        loop {
            if let EngineEvent::Updated(info) = events.recv().await.unwrap() {
                assert_eq!(info.text.status, "Waits until Thursday at 01:00");
                break;
            }
        }
    });
}

/// The browser has handed over its request, but the user pays for these hours.
#[test]
fn verified_downloads_wait_as_well() {
    run(async {
        let (watch, t) = in_the_evening().await;
        let file = t.server.file("/a.bin", MB);
        let info = t.engine.add(request(file.url(), |r| r.verify = true)).await.unwrap();
        assert_eq!((info.state, info.total), (DownloadState::Queued, Some(MB)));
        assert_eq!(info.text.status, "Waits until 01:00");
        watch.set(MONDAY + 26 * HOUR);
        t.delivers(info.id, file.content()).await;
        let missing = request(t.server.url("/missing"), |r| r.verify = true);
        assert!(t.engine.add(missing).await.is_err());
    });
}

#[test]
fn slow_mode() {
    run(async {
        let watch = Watch::at(MONDAY + 8 * HOUR);
        // From 09:00 to 17:00.
        let office = TimeWindow { from: 9 * 60, to: 17 * 60, ..NIGHTS };
        let settings = patch(|s| (s.slow_hours, s.slow_limit) = (Some(office), Some(300 * KB)));
        let t = Fixture::at(&watch, settings).await;
        let file = t.server.mount("/a.bin", Resource::new(content_for("/a.bin", 60 * MB)).throttle(2 * MB));
        let id = t.add(file.url()).await;
        t.wait(id, "speed", |info| info.speed > 2 * MB).await;
        assert!(!t.engine.status().is_slow);

        watch.set(MONDAY + 9 * HOUR);
        eventually("the slow mode", || t.engine.status().is_slow).await;
        t.wait(id, "less speed", |info| info.speed < 600 * KB).await;
        watch.set(MONDAY + 17 * HOUR);
        t.wait(id, "speed again", |info| info.speed > 2 * MB).await;
        assert!(!t.engine.status().is_slow);

        t.engine.update_settings(patch(|s| s.slow_now = Some(true))).await.unwrap();
        assert!(t.engine.status().is_slow);
        t.wait(id, "less speed", |info| info.speed < 600 * KB).await;
    });
}

#[test]
fn hours_that_make_no_sense() {
    run(async {
        let t = Fixture::new().await;
        for window in [
            TimeWindow { days: 0, ..NIGHTS },
            TimeWindow { from: 1440, ..NIGHTS },
            TimeWindow { days: 255, ..NIGHTS },
        ] {
            assert!(t.engine.update_settings(patch(|s| s.download_hours = Some(window))).await.is_err());
            assert!(t.engine.update_settings(patch(|s| s.slow_hours = Some(window))).await.is_err());
        }
        assert!(t.engine.update_settings(patch(|s| s.slow_limit = Some(0))).await.is_err());
        assert_eq!(t.engine.settings().download_hours, TimeWindow::default());
    });
}

/// Also for one that did not have to go back into the queue first.
#[test]
fn a_pause_ends_what_was_resumed_by_hand() {
    run(async {
        let (_, t) = in_the_evening().await;
        let id = t.add(slow_file(&t, "a").url()).await;
        for all in [false, true] {
            t.engine.resume(id).await.unwrap();
            t.state(id, DownloadState::Downloading).await;
            match all {
                false => drop(t.engine.pause(id).await.unwrap()),
                true => t.engine.pause_all().await.unwrap(),
            }
            t.engine.resume_all().await.unwrap();
            sleep(Duration::from_millis(100)).await;
            assert_eq!(t.get(id).text.status, "Waits until 01:00");
        }
    });
}
