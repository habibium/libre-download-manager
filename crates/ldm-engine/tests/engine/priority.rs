use ldm_engine::types::{DownloadState, Priority};
use ldm_testserver::{Content, Handle, Ranges, Resource, content_for};

use crate::support::*;

fn slow(f: &Fixture, path: &str, size: u64) -> Handle {
    f.server.mount(path, Resource::new(content_for(path, size)).throttle(FAST / 8))
}

#[test]
fn higher_priorities_leave_the_queue_first() {
    run(async {
        let f = Fixture::with(patch(|p| p.max_concurrent = Some(1))).await;
        // Cannot be resumed, so nobody takes its place.
        let first = f
            .server
            .mount("/first", Resource::new(Content::new(1, 4 * MB)).throttle(FAST / 4).ranges(Ranges::No));
        let first = f.add(first.url()).await;
        f.progress(first, 100 * KB).await;
        let low =
            f.add_request(request(f.server.file("/low", KB).url(), |r| r.priority = Priority::Low)).await;
        let normal = f.add(f.server.file("/normal", KB).url()).await;
        let high = f.add(f.server.file("/high", KB).url()).await;
        assert_eq!(f.engine.set_priority(high, Priority::High).await.unwrap().priority, Priority::High);
        assert_eq!(f.get(first).state, DownloadState::Downloading);

        for id in [first, high, normal, low] {
            f.completed(id).await;
        }
        let asked = |id| f.server.hits().iter().position(|hit| hit.request.path == id).unwrap();
        assert!(asked("/high") < asked("/normal") && asked("/normal") < asked("/low"));
    });
}

#[test]
fn an_important_download_takes_the_place_of_a_lesser_one() {
    run(async {
        let f = Fixture::with(patch(|p| p.max_concurrent = Some(2))).await;
        let (older, newer) = (slow(&f, "/older", 12 * MB), slow(&f, "/newer", 12 * MB));
        let (first, second) = (f.add(older.url()).await, f.add(newer.url()).await);
        f.progress(first, MB).await;
        f.progress(second, MB).await;

        let urgent = slow(&f, "/urgent", 3 * MB);
        let id = f.add_request(request(urgent.url(), |r| r.priority = Priority::High)).await;
        f.progress(id, KB).await;
        assert_eq!(f.get(second).state, DownloadState::Queued, "the newer one gives way");
        assert!(f.get(first).state.is_active());
        assert!(f.get(second).downloaded >= MB, "and keeps its progress");
        // One place is enough.
        let normal = f.add(f.server.file("/normal", KB).url()).await;
        assert_eq!(f.get(normal).state, DownloadState::Queued);

        f.delivers(id, urgent.content()).await;
        f.delivers(first, older.content()).await;
        f.delivers(second, newer.content()).await;
        assert_little_waste(&newer, 3 * MB);
    });
}

#[test]
fn a_limited_speed_is_shared_by_priority() {
    run(async {
        let f = Fixture::with(patch(|p| p.speed_limit = Some(2 * MB))).await;
        let file = |path: &str| f.server.file(path, 60 * MB).url();
        let high = f.add_request(request(file("/high"), |r| r.priority = Priority::High)).await;
        let low = f.add_request(request(file("/low"), |r| r.priority = Priority::Low)).await;
        // It takes a second until the first measurement.
        f.progress(high, 3 * MB).await;
        let before = (f.get(high).downloaded, f.get(low).downloaded);
        f.progress(high, before.0 + 4 * MB).await;
        let received = (f.get(high).downloaded - before.0, f.get(low).downloaded - before.1);
        assert!(received.0 > 4 * received.1, "{received:?}");
        assert!(received.1 > 0, "nobody starves");
    });
}

#[test]
fn the_priority_survives_a_restart() {
    run(async {
        let mut f = Fixture::new().await;
        let file = f.server.file("/a", KB);
        let id = f
            .add_request(request(file.url(), |r| {
                r.priority = Priority::Low;
                r.start_paused = true;
            }))
            .await;
        f.restart().await;
        assert_eq!(f.get(id).priority, Priority::Low);
    });
}
