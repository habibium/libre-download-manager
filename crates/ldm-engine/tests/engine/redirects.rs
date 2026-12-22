//! Links that lead somewhere else, sometimes only for a while.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use ldm_testserver::{Etag, Resource, TestServer, content_for};

use crate::support::*;

#[test]
fn the_detour_is_taken_once() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let elsewhere = TestServer::start().await;
        let content = content_for("/a.bin", 16 * MB);
        let file = elsewhere.mount("/a.bin", Resource::new(content).throttle(2 * MB));
        // As slow as a server on the other side of the world.
        let link =
            t.server.mount("/link", Resource::redirect(302, file.url()).delay(Duration::from_millis(400)));
        let id = t.add(link.url()).await;
        t.delivers(id, content).await;
        assert!(file.hits().len() >= 4);
        assert_eq!(link.hits().len(), 1);
    });
}

/// Such as those that GitHub and many clouds sign.
#[test]
fn an_expired_target_is_renewed_at_the_original_address() {
    run(async {
        let t = Fixture::with(patch(|s| {
            s.connections = Some(4);
            s.max_retries = Some(1);
        }))
        .await;
        let content = content_for("/a.bin", 16 * MB);
        let version = Arc::new(AtomicU64::new(0));
        let mount = |number: u64| {
            let version = version.clone();
            t.server.mount(
                &format!("/signed-{number}"),
                Resource::new(content).throttle(MB).drop_after(MB, u32::MAX).hook(move |_, resource| {
                    if version.load(Ordering::SeqCst) != number {
                        *resource = resource.clone().fail(403, 1);
                    }
                }),
            )
        };
        let targets: Vec<_> = (0..4).map(mount).collect();
        let current = version.clone();
        let link = Resource::redirect(302, "").hook(move |_, resource| {
            let number = current.load(Ordering::SeqCst);
            resource.redirect = Some((302, format!("/signed-{number}")));
        });
        let link = t.server.mount("/link", link);
        let id = t.add(link.url()).await;
        for step in 1..targets.len() as u64 {
            t.progress(id, step * 3 * MB).await;
            version.store(step, Ordering::SeqCst);
        }
        t.delivers(id, content).await;
        assert!(targets.iter().all(|target| target.sent() > 0));
        assert!(link.hits().len() < 20, "{} detours", link.hits().len());
    });
}

/// Distributions send every request to another mirror, and each has its own idea of an `ETag`.
#[test]
fn a_redirect_to_a_different_server_each_time() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let mirrors: Vec<_> = (0..3)
            .map(|number| {
                let resource = Resource::new(content).etag(Etag::Fixed(format!("\"{number}\"")));
                t.server.mount(&format!("/mirror-{number}"), resource.throttle(2 * MB))
            })
            .collect();
        let turn = AtomicUsize::new(0);
        let link = Resource::redirect(302, "").hook(move |_, resource| {
            let number = turn.fetch_add(1, Ordering::SeqCst) % 3;
            resource.redirect = Some((302, format!("/mirror-{number}")));
        });
        let id = t.add(t.server.mount("/link", link).url()).await;
        t.wait(id, "all connections", |info| info.connections == 4).await;
        t.delivers(id, content).await;
        assert_little_waste(&mirrors[0], 2 * MB);
        assert_eq!(mirrors[1].hits().len() + mirrors[2].hits().len(), 0);
    });
}
