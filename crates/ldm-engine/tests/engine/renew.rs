//! Links that are known already or have stopped working.

use std::time::Duration;

use ldm_engine::types::{AddRequest, DownloadState, EngineEvent, IfKnown};
use ldm_engine::{Engine, EngineConfig, Error};
use ldm_testserver::{Content, Etag, Handle, Resource, TestServer, content_for};
use tokio::time::timeout;

use crate::support::*;

const SIZE: u64 = 12 * MB;

fn content() -> Content {
    content_for("/file.zip", SIZE)
}

#[test]
fn known_links_are_refused_if_somebody_asks_for_that() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", MB);
        let id = t.add(file.url()).await;
        t.completed(id).await;
        let asking = |url: String| request(url, |r| r.if_known = IfKnown::Refuse);
        for url in [file.url(), format!("{}#part", file.url()), format!("{}?utm_source=x", file.url())] {
            for verify in [false, true] {
                let request = AddRequest { verify, ..asking(url.clone()) };
                let error = t.engine.add(request).await.unwrap_err();
                assert!(matches!(error, Error::Known(known) if known == id), "{error:?}");
            }
        }
        assert_eq!(file.hits().len(), t.server.hits().len());
        let other = t.engine.add(asking(format!("{}?id=2", file.url()))).await.unwrap();
        assert_ne!(other.id, id);
        // Without the wish it is loaded once more.
        assert_ne!(t.add(file.url()).await, id);
    });
}

/// A download that has come so far and then lost its link.
async fn expired(t: &Fixture, resource: Resource) -> (u64, Handle) {
    let file = t.server.mount("/file.zip", resource.throttle(2 * MB));
    let id = t
        .add_request(request(file.url(), |r| r.referrer = Some("https://me:pw@page.example/list#x".into())))
        .await;
    t.progress(id, 3 * MB).await;
    t.engine.pause(id).await.unwrap();
    file.update(|resource| resource.failure = Resource::new(content()).fail(403, u32::MAX).failure);
    t.engine.resume(id).await.unwrap();
    let info = t.failed(id).await;
    assert!(info.needs_new_link && info.error.as_ref().unwrap().contains("403"), "{info:#?}");
    assert_eq!(info.page.as_deref(), Some("https://page.example/list"));
    (id, file)
}

#[test]
fn a_new_link_goes_on_where_the_old_one_ended() {
    run(async {
        for etag in [Etag::Strong, Etag::Fixed("\"another\"".into()), Etag::None] {
            let mut t = Fixture::new().await;
            let (id, old) = expired(&t, Resource::new(content())).await;
            t.restart().await;
            assert!(t.get(id).needs_new_link);
            let before = t.get(id).downloaded;
            let new = t.server.mount("/new", Resource::new(content()).etag(etag).throttle(8 * MB));
            let renewed = request(new.url(), |r| r.cookies = Some("a=1".into()));
            let info = t.engine.renew(id, renewed).await.unwrap();
            assert!(!info.needs_new_link && info.error.is_none() && info.url == new.url());
            t.delivers(id, content()).await;
            assert_eq!(t.get(id).filename, "file.zip");
            // What is there was not fetched again, except for some samples and what was on its way.
            assert!(new.sent() < SIZE - before + 2 * MB, "{} bytes, {before} before", new.sent());
            assert!(new.hits().iter().all(|hit| hit.header("cookie") == Some("a=1")));
            drop(old);
        }
    });
}

#[test]
fn a_link_to_another_file_changes_nothing() {
    run(async {
        let t = Fixture::new().await;
        let (id, _) = expired(&t, Resource::new(content())).await;
        let before = t.get(id);
        let other = Content::new(7, SIZE);
        t.server.mount("/other", Resource::new(other));
        t.server.mount("/longer", Resource::new(Content::new(content().seed, SIZE + 1)));
        t.server.mount("/page", Resource::html("Please log in"));
        t.server.mount(
            "/late",
            Resource::new(content()).hook(move |request, resource| {
                // The start is right, and what follows is not.
                if request.range().is_some_and(|(start, _)| start > 0) {
                    resource.body = ldm_testserver::Body::Generated(other);
                }
                resource.etag = Etag::None;
                resource.last_modified = None;
            }),
        );
        for path in ["/other", "/longer", "/page", "/late", "/missing"] {
            let error = t.engine.renew(id, AddRequest::new(t.server.url(path))).await.unwrap_err();
            assert!(matches!(&error, Error::Rejected(message) if !message.is_empty()), "{path}: {error:?}");
            assert_eq!(t.get(id), before);
        }
        let error = t.engine.renew(id, AddRequest::new("nonsense")).await.unwrap_err();
        assert!(matches!(error, Error::Invalid(_)));
        let done = t.add(t.server.file("/done.bin", KB).url()).await;
        t.completed(done).await;
        let error = t.engine.renew(done, AddRequest::new(t.server.url("/done.bin"))).await.unwrap_err();
        assert!(matches!(error, Error::WrongState(_)));
    });
}

#[test]
fn paused_and_running_downloads_change_their_link() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        for pauses in [true, false] {
            let old = t.server.mount("/file.zip", Resource::new(content()).throttle(MB));
            let new = t.server.mount("/new", Resource::new(content()).etag(Etag::None));
            let id = t.add(old.url()).await;
            t.progress(id, 3 * MB).await;
            if pauses {
                t.engine.pause(id).await.unwrap();
            }
            let info = t.engine.renew(id, AddRequest::new(new.url())).await.unwrap();
            assert!(info.state.is_active(), "{info:#?}");
            t.delivers(id, content()).await;
            assert!(new.sent() < SIZE, "{} bytes", new.sent());
            t.engine.remove(id, true).await.unwrap();
        }
    });
}

#[test]
fn the_next_click_in_the_browser_renews_a_download() {
    run(async {
        let t = Fixture::new().await;
        let (id, _) = expired(&t, Resource::new(content())).await;
        assert!(t.engine.await_link(id, true).await.unwrap().awaits_link);
        assert!(t.engine.is_busy());

        // Something else that is clicked meanwhile is a download of its own.
        let same_name = t.server.mount("/x/file.zip", Resource::new(Content::new(9, MB)));
        let same_length = t.server.mount("/y", Resource::new(Content::new(9, SIZE)));
        for file in [&same_name, &same_length] {
            let verified = request(file.url(), |r| (r.verify, r.start_paused) = (true, true));
            let (info, is_new) = t.engine.add_or_find(verified).await.unwrap();
            assert!(is_new && info.id != id);
        }
        assert!(t.get(id).awaits_link);

        let new = t.server.mount("/signed", Resource::new(content()).etag(Etag::None).throttle(8 * MB));
        let verified = request(new.url(), |r| {
            (r.verify, r.expected_size) = (true, Some(SIZE));
            (r.cookies, r.referrer) = (Some("a=2".into()), Some("https://page.example/new".into()));
        });
        let (info, is_new) = t.engine.add_or_find(verified).await.unwrap();
        assert!(!is_new && info.id == id && !info.awaits_link);
        assert_eq!(info.page.as_deref(), Some("https://page.example/new"));
        t.delivers(id, content()).await;
        assert!(new.sent() < SIZE, "{} bytes", new.sent());
    });
}

/// Nobody may be surprised by a click that comes much later.
#[test]
fn waiting_for_a_click_ends() {
    run(async {
        let config = EngineConfig { link_patience: Duration::from_millis(400), ..config(&new_root()) };
        let engine = Engine::open(config).await.unwrap();
        let server = TestServer::start().await;
        let file = server.file("/a.bin", KB);
        let id = engine.add(request(file.url(), |r| r.start_paused = true)).await.unwrap().id;
        assert!(engine.await_link(id, true).await.unwrap().awaits_link);
        let (_, mut events) = engine.subscribe();
        let EngineEvent::Updated(info) =
            timeout(Duration::from_secs(10), events.recv()).await.unwrap().unwrap()
        else {
            panic!("another event")
        };
        assert!(info.id == id && !info.awaits_link && !engine.is_busy());
        let (other, is_new) = engine.add_or_find(request(file.url(), |r| r.verify = true)).await.unwrap();
        assert!(is_new && other.id != id);
    });
}

/// The browser may only have needed fresh cookies.
#[test]
fn the_same_link_counts_as_well() {
    run(async {
        let t = Fixture::new().await;
        let (id, file) = expired(&t, Resource::new(content())).await;
        t.engine.await_link(id, true).await.unwrap();
        file.update(|resource| resource.failure = None);
        let verified = request(file.url(), |r| (r.verify, r.if_known) = (true, IfKnown::Refuse));
        let (info, is_new) = t.engine.add_or_find(verified).await.unwrap();
        assert!(!is_new && info.id == id);
        t.delivers(id, content()).await;
        assert!(!t.engine.is_busy());

        assert!(t.engine.await_link(id, true).await.is_err());
        let other = t.server.file("/b.bin", KB);
        let id = t.add_request(request(other.url(), |r| r.start_paused = true)).await;
        t.engine.await_link(id, true).await.unwrap();
        assert!(!t.engine.await_link(id, false).await.unwrap().awaits_link);
        assert!(t.engine.add_or_find(request(other.url(), |r| r.verify = true)).await.unwrap().1);
    });
}

#[test]
fn which_failures_need_a_new_link() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_retries = Some(1))).await;
        // Never worked, so the address itself is wrong.
        let id = t.add(t.server.url("/missing.zip")).await;
        assert!(!t.failed(id).await.needs_new_link);
        let id = t.add(t.server.url("/missing.zip?Expires=1&Signature=x")).await;
        assert!(t.failed(id).await.needs_new_link);
        // Works after so many requests for the last time.
        let resource = Resource::new(content()).throttle(2 * MB).expire_after(1, 410);
        let id = t.add(t.server.mount("/file.zip", resource).url()).await;
        t.progress(id, MB).await;
        t.engine.pause(id).await.unwrap();
        t.engine.resume(id).await.unwrap();
        assert!(t.failed(id).await.needs_new_link);
        // A server in trouble is not cured by another address.
        let file = t.server.mount("/b.zip", Resource::new(content()).throttle(2 * MB));
        let id = t.add(file.url()).await;
        t.progress(id, MB).await;
        t.engine.pause(id).await.unwrap();
        file.update(|resource| resource.failure = Resource::new(content()).fail(503, u32::MAX).failure);
        t.engine.resume(id).await.unwrap();
        assert!(!t.failed(id).await.needs_new_link);
        // A page about an expired link comes with status 200 as well.
        let page = Resource::html("<html>This link has expired");
        file.update(|resource| *resource = page);
        t.engine.resume(id).await.unwrap();
        t.wait(id, "the page", |info| info.state == DownloadState::Failed && info.needs_new_link).await;
    });
}

#[test]
fn a_page_in_place_of_a_file_is_told() {
    run(async {
        let t = Fixture::new().await;
        let page = "<!DOCTYPE html><title>Watch</title>";
        for (path, kind, is_page) in [
            ("/movie.mp4", "text/html", true),
            ("/movie.mp4", "application/octet-stream", true),
            ("/page.html", "text/html", false),
            ("/watch", "text/html", false),
        ] {
            let resource = Resource::html(page).content_type(kind);
            let id = t.add(t.server.mount(path, resource).url()).await;
            assert_eq!(t.completed(id).await.is_page, is_page, "{path} {kind}");
        }
        let id = t.add(t.server.file("/real.mp4", KB).url()).await;
        assert!(!t.completed(id).await.is_page);
    });
}
