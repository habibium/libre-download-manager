use std::time::Duration;

use ldm_engine::Error;
use ldm_engine::types::{DownloadState, LinkKind};
use ldm_testserver::ftp::{FtpOptions, FtpServer};
use ldm_testserver::{Content, Times, content_for};

use crate::support::*;

fn server(change: impl FnOnce(&mut FtpOptions)) -> FtpServer {
    let mut options = FtpOptions::default();
    change(&mut options);
    FtpServer::start(options)
}

#[test]
fn a_file_over_several_connections() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let ftp = server(|o| o.throttle = 4 * MB);
        let content = content_for("/pub/a b.bin", 16 * MB);
        ftp.file("/pub/a b.bin", content);
        let id = t.add(ftp.url("/pub/a%20b.bin")).await;
        t.wait(id, "several connections", |info| info.connections >= 3).await;
        let info = t.delivers(id, content).await;
        assert_eq!((info.filename.as_str(), info.resumable), ("a b.bin", Some(true)));
        assert!(ftp.peak_sessions() <= 4, "{} sessions", ftp.peak_sessions());
        assert!(ftp.commands().iter().any(|command| command.starts_with("REST ") && command != "REST 0"));
        assert_eq!(ftp.count("PASV"), 0);
    });
}

#[test]
fn sessions_are_used_again() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let ftp = server(|_| {});
        for name in ["/1", "/2", "/3"] {
            ftp.file(name, content_for(name, 100 * KB));
        }
        for name in ["/1", "/2", "/3"] {
            let id = t.add(ftp.url(name)).await;
            t.delivers(id, content_for(name, 100 * KB)).await;
        }
        assert_eq!(ftp.logins(), 1);
    });
}

#[test]
fn pause_and_restart() {
    run(async {
        let mut t = Fixture::new().await;
        let ftp = server(|o| o.throttle = MB);
        let content = content_for("/a.bin", 8 * MB);
        ftp.file("/a.bin", content);
        let id = t.add(ftp.url("/a.bin")).await;
        t.progress(id, 2 * MB).await;
        let paused = t.engine.pause(id).await.unwrap();
        t.restart().await;
        assert!(t.get(id).downloaded >= paused.downloaded.min(2 * MB));
        ftp.update(|o| o.throttle = 0);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content).await;
    });
}

#[test]
fn a_file_that_changes_is_fetched_anew() {
    run(async {
        let t = Fixture::new().await;
        let ftp = server(|o| o.throttle = MB);
        ftp.file("/a.bin", content_for("/a.bin", 6 * MB));
        let id = t.add(ftp.url("/a.bin")).await;
        t.progress(id, 2 * MB).await;
        t.engine.pause(id).await.unwrap();
        let new = Content::new(7, 6 * MB);
        ftp.file("/a.bin", new);
        ftp.update(|o| o.throttle = 0);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, new).await;
    });
}

/// With a limit of one, the parts of a file have to follow each other.
#[test]
fn servers_that_allow_few_sessions() {
    run(async {
        for (max, code) in [(1, 421), (2, 421), (1, 530), (2, 530)] {
            let t = Fixture::with(patch(|s| {
                (s.connections, s.max_retries) = (Some(8), Some(2));
            }))
            .await;
            let ftp = server(|o| {
                (o.max_sessions, o.full_code, o.throttle) = (Some(max), code, 6 * MB);
            });
            let content = content_for("/a.bin", 6 * MB);
            ftp.file("/a.bin", content);
            let id = t.add(ftp.url("/a.bin")).await;
            t.delivers(id, content).await;
            assert!(ftp.peak_sessions() <= max);
        }
    });
}

#[test]
fn servers_that_know_little() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 3 * MB);
        type Change = fn(&mut FtpOptions);
        let cases: [(&str, Change, Option<u64>); 5] = [
            ("no REST", |o| o.has_rest = false, Some(3 * MB)),
            ("no SIZE", |o| o.has_size = false, Some(3 * MB)),
            ("no length at all", |o| (o.has_size, o.tells_length) = (false, false), None),
            ("no EPSV", |o| o.has_epsv = false, Some(3 * MB)),
            ("EPSV that leads nowhere", |o| o.blocks_epsv = true, Some(3 * MB)),
        ];
        for (what, change, total) in cases {
            let ftp = server(|o| {
                o.throttle = 6 * MB;
                change(o);
            });
            ftp.file("/a.bin", content);
            let id = t.add(ftp.url("/a.bin")).await;
            let running = t.progress(id, 100 * KB).await;
            assert_eq!(running.total, total, "{what}");
            t.delivers(id, content).await;
        }
    });
}

#[test]
fn broken_connections() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(2))).await;
        for (size, says_twice, has_size) in [(4 * MB, false, true), (4 * MB, true, true), (MB, false, false)]
        {
            let ftp = server(|o| {
                o.drop_after = Some((300 * KB, Times::exactly(3)));
                (o.says_twice, o.has_size, o.tells_length) = (says_twice, has_size, false);
            });
            let content = content_for("/a.bin", size);
            ftp.file("/a.bin", content);
            let id = t.add(ftp.url("/a.bin")).await;
            t.delivers(id, content).await;
            // The login outlives a file that was cut off.
            assert!(ftp.logins() <= 2, "{} logins", ftp.logins());
        }
    });
}

/// Routers forget the connection for commands while a large file arrives.
#[test]
fn a_server_that_falls_silent_at_the_end() {
    run(async {
        let t = Fixture::new().await;
        let ftp = server(|o| o.is_silent_at_end = true);
        let content = content_for("/a.bin", 2 * MB);
        ftp.file("/a.bin", content);
        let id = t.add(ftp.url("/a.bin")).await;
        t.delivers(id, content).await;
    });
}

#[test]
fn idle_sessions_that_have_ended() {
    run(async {
        let t = Fixture::new().await;
        let ftp = server(|o| o.idle_timeout = Some(Duration::from_millis(200)));
        for name in ["/1", "/2"] {
            ftp.file(name, content_for(name, 100 * KB));
            let id = t.add(ftp.url(name)).await;
            t.delivers(id, content_for(name, 100 * KB)).await;
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        assert_eq!(ftp.logins(), 2);
    });
}

#[test]
fn logins() {
    run(async {
        let t = Fixture::new().await;
        let ftp = server(|o| o.login = Some(("me".into(), "top:secret@".into())));
        let content = content_for("/a.bin", MB);
        ftp.file("/a.bin", content);
        let with = |login: &str| ftp.url("/a.bin").replace("://", &format!("://{login}@"));

        let id = t.add(ftp.url("/a.bin")).await;
        let error = t.failed(id).await.error.unwrap();
        assert!(error.contains("wants a name and a password"), "{error}");
        let id = t.add(with("me:wrong")).await;
        let error = t.failed(id).await.error.unwrap();
        assert!(error.contains("refuses the name or password") && !error.contains("wrong"), "{error}");

        let id = t.add(with("me:top%3Asecret%40")).await;
        t.delivers(id, content).await;
        let host = format!("127.0.0.1:{}", ftp.port());
        t.engine.set_login(&host, "me".into(), "top:secret@".into()).await.unwrap();
        for url in [ftp.url("/a.bin"), with("me")] {
            let id = t.add(url).await;
            t.delivers(id, content).await;
        }
        // The one in the address wins.
        let id = t.add(with("you:wrong")).await;
        t.failed(id).await;
    });
}

#[test]
fn names_and_folders() {
    run(async {
        let t = Fixture::new().await;
        let ftp = server(|o| (o.has_utf8, o.home) = (false, "/home/me".into()));
        let content = content_for("/x", 10 * KB);
        ftp.file(b"/home/me/caf\xe9.txt".as_slice(), content);
        ftp.file("/home/me/sub/b.txt", content);
        ftp.file("/etc/motd", content);
        for (path, name) in [
            ("/caf%E9.txt", "café.txt"),
            ("/caf%C3%A9.txt", "café (1).txt"),
            ("/sub/b.txt", "b.txt"),
            // From the top, as browsers used to read it, and as the standard has it.
            ("/etc/motd", "motd"),
            ("/%2Fetc/motd;type=i", "motd (1)"),
        ] {
            let id = t.add(ftp.url(path)).await;
            assert_eq!(t.delivers(id, content).await.filename, name, "{path}");
        }
        let id = t.add(ftp.url("/missing.txt")).await;
        let info = t.failed(id).await;
        assert_eq!(info.error.as_deref(), Some("the server answered 550 Failed to open file"));
        assert!(!info.needs_new_link);
    });
}

#[test]
fn folders_list_their_files() {
    run(async {
        let t = Fixture::new().await;
        for has_mlsd in [true, false] {
            let ftp = server(|o| o.has_mlsd = has_mlsd);
            let content = content_for("/x", 10 * KB);
            for name in ["/pub/a b.zip", "/pub/sub/c.zip", "/pub/x:y&z<.txt", "/other.zip"] {
                ftp.file(name, content);
            }
            ftp.file(b"/pub/caf\xe9.txt".as_slice(), content);
            for path in ["/pub/", "/pub"] {
                let page = t.engine.page_links(&ftp.url(path), Vec::new()).await.unwrap();
                let found: Vec<_> =
                    page.links.iter().map(|l| (l.url.as_str(), l.label.as_str(), l.kind)).collect();
                let url = |name: &str| ftp.url(&format!("/pub/{name}"));
                let expected = [
                    (url("a%20b.zip"), "a b.zip", LinkKind::File),
                    (url("caf%E9.txt"), "café.txt", LinkKind::File),
                    (url("sub/"), "sub/", LinkKind::Page),
                    (url("x%3Ay%26z%3C.txt"), "x:y&z<.txt", LinkKind::File),
                ];
                let expected: Vec<_> =
                    expected.iter().map(|(url, label, kind)| (url.as_str(), *label, *kind)).collect();
                assert_eq!(found, expected, "{path} {has_mlsd}");
                assert_eq!(page.title, "/pub/");
            }
            let id = t.add(ftp.url("/pub/caf%E9.txt")).await;
            t.delivers(id, content).await;
            t.engine.remove(id, true).await.unwrap();
        }
        let ftp = server(|_| {});
        let error = t.engine.page_links(&ftp.url("/none/"), Vec::new()).await.unwrap_err();
        assert!(matches!(&error, Error::Rejected(message) if message.contains("550")), "{error:?}");
    });
}

#[test]
fn verified_adds() {
    run(async {
        let t = Fixture::new().await;
        let ftp = server(|_| {});
        let content = content_for("/a.bin", 2 * MB);
        ftp.file("/a.bin", content);
        let verified = |path: &str, size: u64| {
            request(ftp.url(path), |r| (r.verify, r.expected_size) = (true, Some(size)))
        };
        for (path, size) in [("/a.bin", 5), ("/b.bin", 2 * MB)] {
            let error = t.engine.add(verified(path, size)).await.unwrap_err();
            assert!(matches!(error, Error::Rejected(_)), "{error:?}");
        }
        let id = t.add_request(verified("/a.bin", 2 * MB)).await;
        t.delivers(id, content).await;
    });
}

#[test]
fn a_mirror_with_ftp() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(6))).await;
        let content = content_for("/a.bin", 24 * MB);
        let ftp = server(|o| o.throttle = 3 * MB);
        ftp.file("/a.bin", content);
        let origin = t.server.mount("/a.bin", ldm_testserver::Resource::new(content).bandwidth(3 * MB));
        let id = t.add_request(request(origin.url(), |r| r.mirrors = vec![ftp.url("/a.bin")])).await;
        t.wait(id, "both sources", |info| info.sources == 2).await;
        t.delivers(id, content).await;
        assert!(t.engine.details(id).unwrap().sources[1].downloaded > 2 * MB);
    });
}

#[test]
fn empty_files() {
    run(async {
        let t = Fixture::new().await;
        let ftp = server(|_| {});
        ftp.file("/empty.bin", content_for("/empty.bin", 0));
        let id = t.add(ftp.url("/empty.bin")).await;
        assert_eq!(t.completed(id).await.state, DownloadState::Completed);
    });
}
