//! The file on the server changes while a download is incomplete. The result
//! must be the new file from the first to the last byte.

use ldm_testserver::{Content, Etag, Handle, Resource, TestServer, content_for};

use crate::support::*;

const OLD: Content = Content::new(1, 12 * MB);

fn mount(server: &TestServer, etag: Etag, last_modified: bool) -> Handle {
    let mut resource = Resource::new(OLD).etag(etag).throttle(MB);
    if !last_modified {
        resource.last_modified = None;
    }
    server.mount("/a.bin", resource)
}

async fn changed_while_paused(etag: Etag, last_modified: bool, new: Content) {
    let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
    let file = mount(&t.server, etag, last_modified);
    let id = t.add(file.url()).await;
    t.progress(id, 4 * MB).await;
    t.engine.pause(id).await.unwrap();
    file.replace(new);
    file.update(|resource| resource.throttle = 0);
    t.engine.resume(id).await.unwrap();
    t.delivers(id, new).await;
    assert_eq!(t.files(), ["a.bin"]);
}

#[test]
fn strong_etag() {
    run(changed_while_paused(Etag::Strong, true, Content::new(2, OLD.size)));
}

#[test]
fn strong_etag_without_date() {
    run(changed_while_paused(Etag::Strong, false, Content::new(2, OLD.size)));
}

#[test]
fn last_modified_only() {
    run(changed_while_paused(Etag::None, true, Content::new(2, OLD.size)));
}

#[test]
fn weak_etag() {
    run(changed_while_paused(Etag::Weak, false, Content::new(2, OLD.size)));
}

#[test]
fn weak_etag_with_date() {
    run(changed_while_paused(Etag::Weak, true, Content::new(2, OLD.size)));
}

#[test]
fn no_validators_but_larger() {
    run(changed_while_paused(Etag::None, false, Content::new(2, OLD.size + 1)));
}

#[test]
fn no_validators_but_smaller() {
    run(changed_while_paused(Etag::None, false, Content::new(2, 6 * MB)));
}

#[test]
fn smaller_than_what_is_already_there() {
    run(changed_while_paused(Etag::Strong, true, Content::new(2, MB)));
}

#[test]
fn now_empty() {
    run(changed_while_paused(Etag::Strong, true, Content::new(2, 0)));
}

#[test]
fn between_two_engines() {
    run(async {
        let mut t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let file = mount(&t.server, Etag::Strong, true);
        let id = t.add(file.url()).await;
        t.progress(id, 4 * MB).await;
        t.engine.shutdown().await;
        let new = Content::new(2, OLD.size);
        file.replace(new);
        file.update(|resource| resource.throttle = 0);
        t.drop_engine();
        t.reopen().await;
        t.delivers(id, new).await;
    });
}

async fn changed_while_running(etag: Etag, last_modified: bool, new: Content) {
    let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
    let file = mount(&t.server, etag, last_modified);
    let id = t.add(file.url()).await;
    t.progress(id, 4 * MB).await;
    file.replace(new);
    file.cut_connections();
    file.update(|resource| resource.throttle = 0);
    t.delivers(id, new).await;
    assert_eq!(t.files(), ["a.bin"]);
}

#[test]
fn while_running_with_etag() {
    run(changed_while_running(Etag::Strong, true, Content::new(2, OLD.size)));
}

#[test]
fn while_running_with_weak_etag() {
    run(changed_while_running(Etag::Weak, false, Content::new(2, OLD.size)));
}

#[test]
fn while_running_with_date_only() {
    run(changed_while_running(Etag::None, true, Content::new(2, OLD.size)));
}

#[test]
fn while_running_with_another_size() {
    run(changed_while_running(Etag::None, false, Content::new(2, OLD.size + 5 * MB)));
}

/// Old responses go on, new requests get the new file.
#[test]
fn while_some_connections_still_deliver_the_old_file() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let (old, new) = (content_for("/a.bin", 16 * MB), Content::new(2, 16 * MB));
        let file = t.server.mount("/a.bin", Resource::new(old).throttle(MB).drop_after(3 * MB, u32::MAX));
        let id = t.add(file.url()).await;
        t.progress(id, 4 * MB).await;
        file.replace(new);
        file.update(|resource| {
            resource.throttle = 4 * MB;
            resource.drop_after = None;
        });
        t.delivers(id, new).await;
    });
}
