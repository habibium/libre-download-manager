//! A device without a network, or without one that may be used.

use std::time::Duration;

use ldm_engine::Engine;
use ldm_engine::types::DownloadState;
use ldm_testserver::{Handle, Resource, content_for};
use tokio::time::sleep;

use crate::support::*;

fn file(t: &Fixture, path: &str) -> Handle {
    t.server.mount(path, Resource::new(content_for(path, 12 * MB)).throttle(FAST / 8))
}

#[test]
fn holding_keeps_progress_and_order() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let (first_file, second_file) = (file(&t, "/first.bin"), file(&t, "/second.bin"));
        let first = t.add(first_file.url()).await;
        let second = t.add(second_file.url()).await;
        t.progress(first, 3 * MB).await;

        t.engine.hold().await;
        let held = t.get(first);
        assert_eq!((held.state, held.connections), (DownloadState::Queued, 0));
        assert!(held.downloaded >= 3 * MB);
        assert!(t.engine.is_busy());
        let hits = first_file.hits().len();
        sleep(Duration::from_millis(500)).await;
        assert_eq!((first_file.hits().len(), second_file.hits().len()), (hits, 0));

        t.engine.release();
        t.state(first, DownloadState::Downloading).await;
        assert_eq!(t.get(second).state, DownloadState::Queued);
        t.delivers(first, first_file.content()).await;
        t.delivers(second, second_file.content()).await;
        assert_little_waste(&first_file, 3 * MB);
    });
}

#[test]
fn a_dead_network_uses_up_no_retries() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_retries = Some(1))).await;
        let file = file(&t, "/a.bin");
        let id = t.add(file.url()).await;
        t.progress(id, MB).await;
        t.server.set_offline(true);
        t.engine.hold().await;
        // Longer than it takes to give up otherwise.
        sleep(Duration::from_secs(1)).await;
        assert_eq!(t.get(id).state, DownloadState::Queued);
        t.server.set_offline(false);
        t.engine.release();
        t.delivers(id, file.content()).await;
    });
}

#[test]
fn everything_else_works_while_holding() {
    run(async {
        let t = Fixture::new().await;
        t.engine.hold().await;
        let (paused_file, removed_file) = (file(&t, "/paused.bin"), file(&t, "/removed.bin"));
        let paused = t.add(paused_file.url()).await;
        let removed = t.add(removed_file.url()).await;
        t.engine.pause(paused).await.unwrap();
        t.engine.remove(removed, false).await.unwrap();
        t.engine.release();
        sleep(Duration::from_millis(300)).await;
        assert_eq!(t.get(paused).state, DownloadState::Paused);

        t.engine.hold().await;
        t.engine.resume(paused).await.unwrap();
        assert_eq!(t.get(paused).state, DownloadState::Queued);
        t.engine.release();
        t.delivers(paused, paused_file.content()).await;
        assert!(removed_file.hits().is_empty());
    });
}

#[test]
fn an_engine_can_open_on_hold() {
    run(async {
        let mut t = Fixture::new().await;
        let file = file(&t, "/a.bin");
        let id = t.add(file.url()).await;
        t.progress(id, MB).await;
        t.engine.shutdown().await;
        t.drop_engine();
        let hits = file.hits().len();

        let mut held = config(t.root());
        held.held = true;
        t.engine = Engine::open(held).await.unwrap();
        sleep(Duration::from_millis(300)).await;
        assert_eq!((t.get(id).state, file.hits().len()), (DownloadState::Queued, hits));
        t.engine.release();
        t.delivers(id, file.content()).await;
    });
}
