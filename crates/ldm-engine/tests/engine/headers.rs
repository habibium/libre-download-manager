use ldm_engine::types::DownloadState;
use ldm_testserver::{Hit, Resource, TestServer, content_for};

use crate::support::*;

const COOKIE: &str = "session=topsecret; theme=dark";

#[test]
fn request_headers_reach_the_server() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 8 * MB);
        let resource = Resource::new(content)
            .throttle(4 * MB)
            .require("Cookie", "session=topsecret")
            .require("Referer", "http://example.com/")
            .require("User-Agent", "Mozilla/5.0 (Test)")
            .require("X-Custom", "a b; c");
        let file = t.server.mount("/a.bin", resource);
        let id = t
            .add_request(request(file.url(), |r| {
                r.cookies = Some(COOKIE.into());
                r.referrer = Some("http://example.com/page?x=1".into());
                r.user_agent = Some("Mozilla/5.0 (Test)".into());
                r.headers = vec![("X-Custom".into(), "a b; c".into())];
            }))
            .await;
        t.delivers(id, content).await;
        assert!(file.hits().len() >= 4);
        assert!(file.hits().iter().all(|hit| hit.header("cookie") == Some(COOKIE)));
    });
}

#[test]
fn plain_requests_identify_the_program_and_nothing_else() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", KB);
        let id = t.add(file.url()).await;
        t.completed(id).await;
        let hit = &file.hits()[0];
        assert!(hit.header("user-agent").is_some_and(|agent| !agent.is_empty()));
        assert_eq!(hit.header("host"), Some(format!("127.0.0.1:{}", t.server.port()).as_str()));
        assert_eq!((hit.header("cookie"), hit.header("referer")), (None, None));
        assert!(hit.header("accept-encoding").is_none_or(|value| value == "identity"));
    });
}

#[test]
fn headers_survive_pause_and_restart() {
    run(async {
        let mut t = Fixture::new().await;
        let content = content_for("/a.bin", 8 * MB);
        let resource = Resource::new(content).throttle(MB).require("Cookie", "session=topsecret");
        let file = t.server.mount("/a.bin", resource);
        let id = t.add_request(request(file.url(), |r| r.cookies = Some(COOKIE.into()))).await;
        t.progress(id, MB).await;
        t.restart().await;
        file.update(|resource| resource.throttle = 0);
        t.delivers(id, content).await;
    });
}

/// Browsers hand over headers that only made sense for their own request.
#[test]
fn unsuitable_headers_do_no_harm() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 8 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).gzip().throttle(8 * MB));
        let headers = [
            ("Accept-Encoding", "gzip, deflate, br, zstd"),
            ("Range", "bytes=100-"),
            ("If-Range", "\"something\""),
            ("If-None-Match", "*"),
            ("Connection", "keep-alive"),
            ("Content-Length", "5"),
            ("Transfer-Encoding", "chunked"),
            ("Host", "example.com"),
        ];
        let id = t
            .add_request(request(file.url(), |r| {
                r.headers = headers.map(|(name, value)| (name.into(), value.into())).into();
            }))
            .await;
        t.delivers(id, content).await;
    });
}

#[test]
fn header_injection() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", KB);
        let evil = "a\r\nX-Injected: yes";
        let requests = [
            request(file.url(), |r| r.headers = vec![("X-Value".into(), evil.into())]),
            request(file.url(), |r| r.headers = vec![("X-A: b\r\nX-Injected".into(), "yes".into())]),
            request(file.url(), |r| r.cookies = Some(evil.into())),
            request(file.url(), |r| r.referrer = Some(evil.into())),
            request(file.url(), |r| r.user_agent = Some(evil.into())),
            request(format!("{}\r\nX-Injected: yes", file.url()), |_| {}),
            request(format!("{} HTTP/1.1\r\nX-Injected: yes\r\n", file.url()), |_| {}),
        ];
        for request in requests {
            if let Ok(info) = t.engine.add(request).await {
                t.wait(info.id, "an end", |info| info.state.is_finished()).await;
            }
        }
        assert!(t.server.hits().iter().all(|hit| hit.header("x-injected").is_none()));
    });
}

fn has_credentials(hit: &Hit) -> bool {
    hit.request.headers.iter().any(|(_, value)| value.contains("topsecret"))
}

#[test]
fn credentials_stay_with_the_origin() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let elsewhere = TestServer::start().await;
        let foreign = elsewhere.file("/foreign.bin", 8 * MB);
        let other_host = t.server.file("/other-host.bin", 8 * MB);
        let own = t.server.mount(
            "/own.bin",
            Resource::new(content_for("/own.bin", 8 * MB)).require("Cookie", "session=topsecret"),
        );
        t.server.mount("/to-port", Resource::redirect(302, foreign.url()));
        t.server.mount("/to-host", Resource::redirect(307, other_host.url_on("localhost")));
        t.server.mount("/to-own", Resource::redirect(302, "/own.bin"));
        t.server.mount("/twice", Resource::redirect(301, "/to-port"));

        for (path, target) in
            [("/to-port", &foreign), ("/twice", &foreign), ("/to-host", &other_host), ("/to-own", &own)]
        {
            let id = t
                .add_request(request(t.server.url(path), |r| {
                    r.cookies = Some(COOKIE.into());
                    r.referrer = Some(t.server.url("/page?topsecret"));
                    r.headers = vec![
                        ("authorization".into(), "Bearer topsecret".into()),
                        ("COOKIE".into(), "extra=topsecret".into()),
                    ];
                }))
                .await;
            t.delivers(id, target.content()).await;
        }
        assert!(!foreign.hits().is_empty() && !other_host.hits().is_empty());
        assert!(!foreign.hits().iter().any(has_credentials), "sent to another port");
        assert!(!other_host.hits().iter().any(has_credentials), "sent to another host");
        assert!(own.hits().iter().all(has_credentials));
    });
}

#[test]
fn credentials_stay_with_the_origin_after_a_resume() {
    run(async {
        let mut t = Fixture::new().await;
        let elsewhere = TestServer::start().await;
        let content = content_for("/a.bin", 8 * MB);
        let foreign = elsewhere.mount("/a.bin", Resource::new(content).throttle(MB));
        t.server.mount("/start", Resource::redirect(302, foreign.url()));
        let secrets = request(t.server.url("/start"), |r| {
            r.cookies = Some(COOKIE.into());
            r.referrer = Some(t.server.url("/page?topsecret"));
        });
        let id = t.add_request(secrets).await;
        t.progress(id, MB).await;
        t.engine.pause(id).await.unwrap();
        t.restart().await;
        foreign.update(|resource| resource.throttle = 0);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
        assert!(!foreign.hits().iter().any(has_credentials));
    });
}

#[test]
fn a_missing_cookie_is_reported() {
    run(async {
        let t = Fixture::new().await;
        let resource = Resource::new(content_for("/a.bin", MB)).require("Cookie", "session=topsecret");
        let id = t.add(t.server.mount("/a.bin", resource).url()).await;
        let info = t.failed(id).await;
        assert_eq!(info.state, DownloadState::Failed);
        assert!(info.error.unwrap().contains("403"));
    });
}

/// The address of a page may hold a password, or a token that opens it.
#[test]
fn only_its_own_server_hears_the_address_of_a_page() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let elsewhere = TestServer::start().await;
        let (own, foreign) = (t.server.file("/own.bin", 8 * MB), elsewhere.file("/foreign.bin", 8 * MB));
        t.server.mount("/to-own", Resource::redirect(302, "/own.bin"));
        t.server.mount("/to-foreign", Resource::redirect(302, foreign.url()));
        elsewhere.mount("/back", Resource::redirect(302, own.url()));
        let page = t.server.url("/album?token=topsecret");
        let written = format!("{}#top", page.replace("://", "://me:topsecret@"));
        let only_server = t.server.url("/");

        for (url, file, expected) in [
            (own.url(), &own, Some(&page)),
            (t.server.url("/to-own"), &own, Some(&page)),
            (foreign.url(), &foreign, Some(&only_server)),
            (t.server.url("/to-foreign"), &foreign, Some(&only_server)),
            (elsewhere.url("/back"), &own, Some(&only_server)),
        ] {
            for is_header in [false, true] {
                let seen = file.hits().len();
                let id = t.add_request(request(url.clone(), |r| match is_header {
                    true => r.headers = vec![("REFERER".into(), written.clone())],
                    false => r.referrer = Some(written.clone()),
                }));
                let id = id.await;
                let info = t.delivers(id, file.content()).await;
                assert_eq!(info.page.as_ref(), Some(&page), "to go back to it");
                let hits = file.hits().split_off(seen);
                assert!(!hits.is_empty());
                for hit in hits {
                    assert_eq!(hit.header("referer"), expected.map(String::as_str), "{url}");
                }
            }
        }

        // Whatever is encrypted stays that.
        let seen = own.hits().len();
        let secure = request(own.url(), |r| r.referrer = Some(page.replace("http:", "https:")));
        let id = t.add_request(secure).await;
        t.completed(id).await;
        assert!(own.hits()[seen..].iter().all(|hit| hit.header("referer").is_none()));
    });
}
