//! Answers that look like success but are not the file: login pages, notes
//! about too many connections, whole files where a part was wanted.

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ldm_engine::Error;
use ldm_engine::types::{AddRequest, DownloadState};
use ldm_testserver::{Content, Ranges, Resource, content_for};

use crate::support::*;

const PAGE: &str = "<h1>Please log in</h1>";

fn verified(url: String, content: Content) -> AddRequest {
    request(url, |r| {
        r.verify = true;
        r.expected_size = Some(content.size);
    })
}

/// A resource that turns into a page as soon as the switch is on.
fn expiring(content: Content, throttle: u64) -> (Resource, Arc<AtomicBool>) {
    let expired = Arc::new(AtomicBool::new(false));
    let switch = expired.clone();
    let resource = Resource::new(content).throttle(throttle).hook(move |_, resource| {
        if switch.load(Ordering::SeqCst) {
            *resource = Resource::html(PAGE);
        }
    });
    (resource, expired)
}

#[test]
fn a_page_for_additional_connections_is_not_the_file() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.zip", 12 * MB);
        let requests = AtomicUsize::new(0);
        let resource = Resource::new(content).throttle(6 * MB).hook(move |_, resource| {
            // The first request comes from `verify` and feeds the first connection.
            if requests.fetch_add(1, Ordering::SeqCst) > 0 {
                *resource = Resource::html("too many connections");
            }
        });
        let file = t.server.mount("/a.zip", resource);
        let info = t.engine.add(verified(file.url(), content)).await.unwrap();
        t.delivers(info.id, content).await;
        assert_eq!(t.files(), ["a.zip"]);
    });
}

#[test]
fn a_login_page_does_not_replace_a_paused_download() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.iso", 12 * MB);
        let (resource, expired) = expiring(content, MB);
        let file = t.server.mount("/a.iso", resource);
        let id = t.add(file.url()).await;
        t.progress(id, 6 * MB).await;
        let paused = t.engine.pause(id).await.unwrap();

        expired.store(true, Ordering::SeqCst);
        t.engine.resume(id).await.unwrap();
        let failed = t.failed(id).await;
        assert!(failed.error.unwrap().contains("web page"));
        assert_eq!(failed.downloaded, paused.downloaded);
        assert_eq!(t.files(), ["a.iso.part"]);

        expired.store(false, Ordering::SeqCst);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        assert_little_waste(&file, 3 * MB);
    });
}

#[test]
fn a_session_that_expires_while_running() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.iso", 12 * MB);
        let (resource, expired) = expiring(content, MB);
        let file = t.server.mount("/a.iso", resource);
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        expired.store(true, Ordering::SeqCst);
        file.cut_connections();
        assert!(t.failed(id).await.downloaded >= MB);
        assert_eq!(t.files(), ["a.iso.part"]);
    });
}

#[test]
fn a_verified_download_accepts_only_the_verified_length() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 8 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let request = AddRequest { start_paused: true, ..verified(file.url(), content) };
        let id = t.add_request(request).await;
        file.replace(Content::new(2, 5 * MB));
        t.engine.resume(id).await.unwrap();
        assert!(t.failed(id).await.error.unwrap().contains("different file"));
    });
}

#[test]
fn a_single_whole_answer_does_not_cost_the_progress() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 16 * MB);
        let ignore = Arc::new(AtomicUsize::new(0));
        let left = ignore.clone();
        let resource = Resource::new(content).throttle(2 * MB).hook(move |_, resource| {
            if left.try_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1)).is_ok() {
                resource.ranges = Ranges::Ignored;
            }
        });
        let file = t.server.mount("/a.bin", resource);
        let id = t.add(file.url()).await;
        t.progress(id, 8 * MB).await;
        t.engine.pause(id).await.unwrap();
        // One for the request that resumes, one for an additional connection.
        ignore.store(2, Ordering::SeqCst);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        assert_little_waste(&file, 6 * MB);
    });
}

#[test]
fn a_range_of_unknown_total_is_not_the_whole_file() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 3 * MB);
        let resource = Resource::new(content).hook(|request, resource| {
            if request.header("range").is_some() {
                let part = "x".repeat(MB as usize);
                *resource = Resource::html(part).content_type("application/octet-stream");
                resource.ranges = Ranges::UnknownTotal;
            }
        });
        let file = t.server.mount("/a.bin", resource);
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
    });
}

#[test]
fn compressed_answers_are_left_to_the_browser() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/data.json", MB);
        let resource = Resource::new(content).header("Content-Encoding", "gzip");
        let file = t.server.mount("/data.json", resource);
        let error = t.engine.add(verified(file.url(), content)).await.unwrap_err();
        assert!(matches!(error, Error::Rejected(_)), "{error:?}");
        assert!(t.engine.list().is_empty());

        // Without anybody to fall back on, at least the name tells the truth.
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert_eq!(t.files(), ["data.json.gz"]);
    });
}

#[test]
fn a_verified_download_that_cannot_be_saved_is_rejected() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", MB);
        fs::write(t.root().join("blocked"), "").unwrap();
        let directory = Some(t.root().join("blocked/folder"));
        let request = AddRequest { directory, ..verified(file.url(), file.content()) };
        let error = t.engine.add(request).await.unwrap_err();
        assert!(matches!(error, Error::Rejected(_)), "{error:?}");
        assert!(t.engine.list().is_empty());
    });
}

#[test]
fn a_verified_download_does_not_queue() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let slow = Resource::new(content_for("/slow.bin", 8 * MB)).throttle(100 * KB);
        t.add(t.server.mount("/slow.bin", slow).url()).await;
        let requests = AtomicUsize::new(0);
        let content = content_for("/once.bin", 300 * KB);
        let resource = Resource::new(content).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) > 0 {
                *resource = resource.clone().fail(403, 1);
            }
        });
        let once = t.server.mount("/once.bin", resource);
        let info = t.engine.add(verified(once.url(), content)).await.unwrap();
        t.delivers(info.id, content).await;
    });
}

#[test]
fn an_absent_folder_does_not_cost_the_progress() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 6 * MB).await;
        t.engine.pause(id).await.unwrap();
        fs::rename(t.downloads(), t.root().join("unplugged")).unwrap();
        t.engine.resume(id).await.unwrap();
        assert!(t.failed(id).await.error.unwrap().contains("not available"));
        fs::rename(t.root().join("unplugged"), t.downloads()).unwrap();
        file.update(|resource| resource.throttle = FAST);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        assert_little_waste(&file, 3 * MB);
    });
}

#[test]
fn servers_that_never_get_anywhere_are_given_up() {
    run(async {
        let t = Fixture::with(patch(|s| {
            s.connections = Some(1);
            s.max_retries = Some(3);
        }))
        .await;
        let content = content_for("/ignores.bin", 900 * KB);
        let ignores = Resource::new(content).ranges(Ranges::Ignored).drop_after(500 * KB, u32::MAX);
        let ignores = t.server.mount("/ignores.bin", ignores);
        let short = Resource::new(content_for("/short.bin", 900 * KB)).ranges(Ranges::WrongTotal(MB));
        let short = t.server.mount("/short.bin", short);
        for file in [&ignores, &short] {
            let id = t.add(file.url()).await;
            t.wait(id, "the end", |info| info.state == DownloadState::Failed).await;
            assert!(file.hits().len() < 40, "{} requests", file.hits().len());
        }
    });
}

/// Like PHP with an open session.
#[test]
fn a_server_that_answers_one_request_at_a_time() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 8 * MB);
        let requests = AtomicUsize::new(0);
        let resource = Resource::new(content).throttle(4 * MB).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) > 0 {
                resource.delay = Duration::from_secs(8);
            }
        });
        let file = t.server.mount("/a.bin", resource);
        let start = Instant::now();
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
        // Nobody takes over a request that is merely waiting for its answer.
        assert!(file.hits().len() <= 6, "{} requests", file.hits().len());
    });
}
