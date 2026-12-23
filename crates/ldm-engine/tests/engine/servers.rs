//! Servers that do less than, or something other than, what the engine asks for.

use std::time::Duration;

use ldm_engine::types::DownloadState;
use ldm_testserver::{Framing, Ranges, Resource, content_for};

use crate::support::*;

#[test]
fn without_range_support() {
    run(async {
        let t = Fixture::new().await;
        for (path, ranges) in [("/none.bin", Ranges::No), ("/ignored.bin", Ranges::Ignored)] {
            let content = content_for(path, 10 * MB);
            let file = t.server.mount(path, Resource::new(content).ranges(ranges).throttle(10 * MB));
            let id = t.add(file.url()).await;
            let info = t.delivers(id, content).await;
            assert_eq!(info.resumable, Some(false), "{path}");
            assert_little_waste(&file, 2 * MB);
        }
        assert_eq!(t.files(), ["ignored.bin", "none.bin"]);
    });
}

#[test]
fn unknown_length() {
    run(async {
        let t = Fixture::new().await;
        for (path, framing) in [("/chunked.bin", Framing::Chunked), ("/close.bin", Framing::UntilClose)] {
            let content = content_for(path, 4 * MB);
            let resource = Resource::new(content).unknown_length(framing).throttle(2 * MB);
            let file = t.server.mount(path, resource);
            let id = t.add(file.url()).await;
            let running = t.progress(id, MB).await;
            assert_eq!((running.total, running.fraction(), running.eta_seconds), (None, None, None));
            assert_eq!(running.resumable, Some(false));

            let info = t.completed(id).await;
            content.assert_file(&info.path());
            assert_eq!((info.downloaded, info.fraction()), (content.size, Some(1.0)));
            assert_eq!(file.hits().len(), 1);
        }
    });
}

#[test]
fn a_broken_chunked_transfer_is_not_mistaken_for_a_complete_one() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 3 * MB);
        let resource = Resource::new(content).unknown_length(Framing::Chunked).drop_after(MB, 1);
        let file = t.server.mount("/a.bin", resource);
        let id = t.add(file.url()).await;
        let info = t.completed(id).await;
        content.assert_file(&info.path());
        assert_eq!(file.hits().len(), 2);
    });
}

#[test]
fn a_reset_ends_a_close_delimited_transfer_with_an_error() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 3 * MB);
        let mut resource = Resource::new(content).unknown_length(Framing::UntilClose).drop_after(MB, 1);
        resource.drop_with_reset = true;
        let file = t.server.mount("/a.bin", resource);
        let id = t.add(file.url()).await;
        content.assert_file(&t.completed(id).await.path());
    });
}

#[test]
fn zero_bytes() {
    run(async {
        let t = Fixture::new().await;
        let empty = |path| Resource::new(content_for(path, 0));
        let mut lenient = empty("/200");
        lenient.empty_is_416 = false;
        t.server.mount("/200", lenient);
        t.server.mount("/416", empty("/416"));
        t.server.mount("/chunked", empty("/chunked").unknown_length(Framing::Chunked));
        t.server.mount("/close", empty("/close").unknown_length(Framing::UntilClose));
        for path in ["/200", "/416", "/chunked", "/close"] {
            let id = t.add(t.server.url(path)).await;
            let info = t.completed(id).await;
            assert_eq!((info.downloaded, info.fraction()), (0, Some(1.0)), "{path}");
            assert_eq!(std::fs::metadata(info.path()).unwrap().len(), 0, "{path}");
        }
        assert_eq!(t.files(), ["200", "416", "chunked", "close"]);
    });
}

#[test]
fn content_is_stored_exactly_as_the_origin_has_it() {
    run(async {
        let t = Fixture::new().await;
        // Compresses only if asked to, so an engine that asks ends up with the wrong bytes.
        let negotiated = content_for("/negotiated.txt", 3 * MB);
        let file =
            t.server.mount("/negotiated.txt", Resource::new(negotiated).gzip().content_type("text/plain"));
        let id = t.add(file.url()).await;
        t.delivers(id, negotiated).await;

        // Common for .tar.gz files: the label describes the file, there is nothing to undo.
        let labelled = content_for("/a.tar.gz", 3 * MB);
        let resource = Resource::new(labelled).header("Content-Encoding", "gzip");
        let id = t.add(t.server.mount("/a.tar.gz", resource).url()).await;
        t.delivers(id, labelled).await;
    });
}

/// Whatever the engine makes of such a server, it must not store wrong data.
#[test]
fn wrong_ranges_never_corrupt_the_file() {
    run(async {
        let t = Fixture::with(patch(|s| {
            s.connections = Some(4);
            s.max_retries = Some(2);
        }))
        .await;
        let cases = [
            ("/shifted.bin", Ranges::Shifted(100)),
            ("/unlabelled.bin", Ranges::Unlabelled),
            ("/total.bin", Ranges::WrongTotal(5 * MB)),
        ];
        for (path, ranges) in cases {
            let content = content_for(path, 16 * MB);
            let file = t.server.mount(path, Resource::new(content).throttle(8 * MB));
            let id = t.add(file.url()).await;
            t.progress(id, 2 * MB).await;
            t.engine.pause(id).await.unwrap();
            file.update(|resource| resource.ranges = ranges);
            t.engine.resume(id).await.unwrap();
            let info = t.wait(id, "an end", |info| info.state.is_finished()).await;
            if info.state == DownloadState::Completed {
                content.assert_file(&info.path());
            }
        }
    });
}

/// RFC 9110 allows a server to send less than the requested range.
#[test]
fn ranges_that_are_shorter_than_requested() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).ranges(Ranges::Capped(500 * KB)));
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert_little_waste(&file, 2 * MB);
    });
}

#[test]
fn ranges_without_a_total() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 6 * MB);
        let resource = Resource::new(content).ranges(Ranges::UnknownTotal).throttle(4 * MB);
        let file = t.server.mount("/a.bin", resource);
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        t.engine.pause(id).await.unwrap();
        t.engine.resume(id).await.unwrap();
        let info = t.completed(id).await;
        content.assert_file(&info.path());
    });
}

/// For example another machine behind the same load balancer.
#[test]
fn range_support_that_disappears() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        for (path, ranges) in [("/none.bin", Ranges::No), ("/ignored.bin", Ranges::Ignored)] {
            let content = content_for(path, 12 * MB);
            let file = t.server.mount(path, Resource::new(content).throttle(2 * MB));
            let id = t.add(file.url()).await;
            t.progress(id, 6 * MB).await;
            t.engine.pause(id).await.unwrap();
            file.update(|resource| {
                resource.ranges = ranges;
                resource.throttle = 0;
            });
            t.engine.resume(id).await.unwrap();
            t.delivers(id, content).await;
        }
    });
}

#[test]
fn redirects() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/files/target.bin", 3 * MB);
        t.server.mount("/absolute", Resource::redirect(302, file.url()));
        t.server.mount("/host", Resource::redirect(301, "/files/target.bin"));
        t.server.mount("/one/two/relative", Resource::redirect(307, "../../files/./target.bin"));
        t.server.mount("/chain", Resource::redirect(308, "/one/two/relative"));
        t.server.mount("/other", Resource::redirect(303, file.url_on("localhost")));
        for path in ["/absolute", "/host", "/one/two/relative", "/chain", "/other"] {
            let id = t.add(t.server.url(path)).await;
            let info = t.delivers(id, file.content()).await;
            assert!(info.filename.starts_with("target"), "{path} is called {}", info.filename);
        }
    });
}

#[test]
fn a_redirect_loop_fails_soon() {
    run(async {
        let t = Fixture::new().await;
        t.server.mount("/loop", Resource::redirect(302, "/loop"));
        let id = t.add(t.server.url("/loop")).await;
        let info = tokio::time::timeout(Duration::from_secs(10), t.failed(id)).await.unwrap();
        assert!(info.error.unwrap().to_lowercase().contains("redirect"));
        assert!(t.server.hits().len() < 100);
        assert!(t.files().is_empty());
    });
}

#[test]
fn slow_response_headers() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", MB);
        let file = t.server.mount("/a.bin", Resource::new(content).delay(Duration::from_millis(700)));
        let id = t.add(file.url()).await;
        assert_eq!(t.state(id, DownloadState::Connecting).await.resumable, None);
        t.delivers(id, content).await;
    });
}
