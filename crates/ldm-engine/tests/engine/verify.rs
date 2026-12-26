use std::net::TcpListener;
use std::time::{Duration, Instant};

use ldm_engine::Error;
use ldm_engine::types::{AddRequest, DownloadState};
use ldm_testserver::{Framing, Resource, content_for};

use crate::support::*;

fn verified(url: impl Into<String>, expected_size: Option<u64>) -> AddRequest {
    request(url, |r| {
        r.verify = true;
        r.expected_size = expected_size;
    })
}

async fn assert_rejected(t: &Fixture, request: AddRequest) -> String {
    let before = tree(&t.state_dir());
    let error = t.engine.add(request).await.expect_err("accepted");
    let Error::Rejected(message) = error else { panic!("{error:?}") };
    assert!(!message.is_empty());
    assert!(t.engine.list().is_empty());
    assert!(!t.engine.is_busy());
    assert!(t.files().is_empty(), "{:?}", t.files());
    assert_eq!(tree(&t.state_dir()), before);
    message
}

#[test]
fn accepts_what_the_server_hands_out() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a", 8 * MB);
        let file = t.server.mount("/a", Resource::new(content).throttle(8 * MB));
        for expected in [None, Some(content.size)] {
            let info = t.engine.add(verified(file.url(), expected)).await.unwrap();
            assert!(!file.hits().is_empty(), "answered before asking the server");
            t.delivers(info.id, content).await;
        }
    });
}

/// The first response has arrived by then, so nothing is provisional any more.
#[test]
fn the_answer_has_the_final_name_and_size() {
    run(async {
        let t = Fixture::new().await;
        let resource = Resource::new(content_for("/a", 8 * MB)).disposition("attachment; filename=real.bin");
        let file = t.server.mount("/a", resource.throttle(MB));
        let info = t.engine.add(verified(file.url(), None)).await.unwrap();
        assert_eq!((info.filename.as_str(), info.total), ("real.bin", Some(8 * MB)));
    });
}

#[test]
fn an_unknown_length_is_fine_unless_a_length_is_expected() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", MB);
        let file = t.server.mount("/a.bin", Resource::new(content).unknown_length(Framing::Chunked));
        assert_rejected(&t, verified(file.url(), Some(content.size))).await;
        let info = t.engine.add(verified(file.url(), None)).await.unwrap();
        content.assert_file(&t.completed(info.id).await.path());
    });
}

#[test]
fn accepts_empty_files() {
    run(async {
        let t = Fixture::new().await;
        let info = t.engine.add(verified(t.server.file("/empty.bin", 0).url(), Some(0))).await.unwrap();
        t.completed(info.id).await;
    });
}

#[test]
fn rejects_errors() {
    run(async {
        let t = Fixture::new().await;
        for status in [403, 404, 500, 503] {
            let resource = Resource::new(content_for("/a.bin", MB)).fail(status, u32::MAX);
            let file = t.server.mount("/a.bin", resource);
            let message = assert_rejected(&t, verified(file.url(), None)).await;
            assert!(message.contains(&status.to_string()), "{message}");
        }
        let protected = Resource::new(content_for("/a.bin", MB)).require("Cookie", "a=1");
        let file = t.server.mount("/a.bin", protected);
        assert_rejected(&t, verified(file.url(), None)).await;
        let with_cookie = AddRequest { cookies: Some("a=1".into()), ..verified(file.url(), None) };
        let info = t.engine.add(with_cookie).await.unwrap();
        t.delivers(info.id, file.content()).await;
    });
}

#[test]
fn rejects_another_size() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", MB);
        assert_rejected(&t, verified(file.url(), Some(MB + 1))).await;
        assert_rejected(&t, verified(file.url(), Some(0))).await;
        eventually("closed connections", || file.active() == 0).await;
    });
}

#[test]
fn rejects_unreachable_servers() {
    run(async {
        let t = Fixture::new().await;
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_rejected(&t, verified(format!("http://127.0.0.1:{port}/a.bin"), None)).await;
        let resource = Resource::new(content_for("/a.bin", MB)).hang_up(u32::MAX);
        assert_rejected(&t, verified(t.server.mount("/a.bin", resource).url(), None)).await;
        t.server.mount("/loop", Resource::redirect(302, "/loop"));
        assert_rejected(&t, verified(t.server.url("/loop"), None)).await;
    });
}

/// The browser waits for the answer, so a full queue must not delay it.
#[test]
fn answers_while_the_queue_is_full() {
    run_timed(async || {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let slow = t.server.mount("/slow.bin", Resource::new(content_for("/", 20 * MB)).throttle(100 * KB));
        let first = t.add(slow.url()).await;
        t.state(first, DownloadState::Downloading).await;
        let file = t.server.file("/a.bin", 5 * MB);
        let start = Instant::now();
        let info = t.engine.add(verified(file.url(), Some(5 * MB))).await.unwrap();
        assert!(start.elapsed() < Duration::from_secs(3));
        let error = t.engine.add(verified(t.server.url("/missing"), None)).await.unwrap_err();
        assert!(matches!(error, Error::Rejected(_)), "{error:?}");
        assert_eq!(t.engine.list().len(), 2);
        t.engine.remove(first, false).await.unwrap();
        t.delivers(info.id, file.content()).await;
    });
}

#[test]
fn unacceptable_urls() {
    run(async {
        let t = Fixture::new().await;
        let urls = [
            "",
            "nonsense",
            "sftp://127.0.0.1/a.bin",
            "ftp://127.0.0.1/a%0d%0aDELE%20b",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/plain,hello",
            "blob:http://127.0.0.1/5",
            "http://",
            "http://127.0.0.1:99999/a.bin",
        ];
        for url in urls {
            for verify in [false, true] {
                let error = t.engine.add(request(url, |r| r.verify = verify)).await.expect_err(url);
                assert!(matches!(&error, Error::Invalid(message) if !message.is_empty()), "{url}: {error:?}");
            }
        }
        assert!(t.engine.list().is_empty());
    });
}
