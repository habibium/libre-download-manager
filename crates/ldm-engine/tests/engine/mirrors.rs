//! Parts of one file from several servers.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ldm_engine::types::{AddRequest, DownloadState, SourceRole, SourceState};
use ldm_engine::{Engine, Error};
use ldm_testserver::{Content, Etag, Ranges, Resource, TestServer, content_for};
use tokio::time::sleep;

use crate::network::*;
use crate::support::*;

const SIZE: u64 = 24 * MB;

fn content() -> Content {
    content_for("/a.bin", SIZE)
}

fn mirrored(url: String, mirrors: &[String]) -> AddRequest {
    request(url, |r| r.mirrors = mirrors.to_vec())
}

fn slow(speed: u64) -> Resource {
    Resource::new(content()).bandwidth(speed)
}

/// An origin that says where else the file is and what its checksum is.
fn announcing(mirrors: &[&Host]) -> Resource {
    let links = mirrors.iter().enumerate();
    links.fold(slow(3 * MB).digest(), |resource, (index, host)| {
        resource.header("Link", &format!("<{}>; rel=duplicate; pri={}", host.url("/a.bin"), index + 1))
    })
}

#[test]
fn servers_add_up() {
    run_timed(async || {
        let (t, [origin, first, second]) =
            network(["origin.test", "first.test", "second.test"], patch(|_| {})).await;
        let content = content_for("/a.bin", 40 * MB);
        origin.server.mount("/a.bin", Resource::new(content).bandwidth(3 * MB));
        let mirrors = [&first, &second].map(|host| {
            host.server.mount("/a.bin", Resource::new(content).bandwidth(2 * MB).etag(Etag::None));
            host.url("/a.bin")
        });
        let start = Instant::now();
        let id = t.add_request(mirrored(origin.url("/a.bin"), &mirrors)).await;
        t.wait(id, "all sources", |info| info.sources == 3).await;
        for host in ["origin.test", "first.test", "second.test"] {
            assert_eq!(t.source(id, host).state, SourceState::Active);
        }
        t.wait(id, "progress", |info| info.downloaded > 20 * MB).await;
        assert!(t.get(id).connections <= 8);
        let details = t.engine.details(id).unwrap();
        assert!(details.connections.iter().any(|connection| connection.source == 2), "{details:#?}");
        t.delivers(id, content).await;

        // The origin alone needs 13.3 s, all of them together 5.7 s.
        let elapsed = start.elapsed().as_secs_f64();
        assert!(elapsed < 8.0, "took {elapsed} s");
        let shares = shares(&t, id, content);
        assert!(shares.iter().all(|&share| share > 5 * MB), "{shares:?}");
        assert!(shares[0] > shares[1] && shares[0] > shares[2], "{shares:?}");
        assert_eq!(t.source(id, "first.test").role, SourceRole::Mirror);
    });
}

#[test]
fn a_mirror_with_another_version_is_not_used() {
    run(async {
        let names =
            ["origin.test", "same-length.test", "longer.test", "page.test", "whole.test", "gone.test"];
        let (t, [origin, same_length, longer, page, whole, gone]) = network(names, patch(|_| {})).await;
        let file = origin.server.mount("/a.bin", slow(6 * MB));
        let other = same_length.server.mount("/a.bin", Resource::new(Content::new(7, SIZE)));
        longer.server.mount("/a.bin", Resource::new(Content::new(7, SIZE + 1)));
        page.server.mount("/a.bin", Resource::html("please log in").ranges(Ranges::No));
        whole.server.mount("/a.bin", Resource::new(content()).ranges(Ranges::No));
        let mirrors = [&same_length, &longer, &page, &whole, &gone].map(|host| host.url("/a.bin"));
        let id = t.add_request(mirrored(origin.url("/a.bin"), &mirrors)).await;
        for (host, reason) in [
            ("same-length.test", "another version"),
            ("longer.test", "another version"),
            ("page.test", "web page"),
            ("whole.test", "cannot send parts"),
            ("gone.test", "404"),
        ] {
            let note = t.refused(id, host).await;
            assert!(note.contains(reason), "{host}: {note}");
        }
        t.delivers(id, content()).await;
        assert_eq!(shares(&t, id, content()), [SIZE, 0, 0, 0, 0, 0]);
        assert!(other.sent() < 200 * KB, "{} bytes", other.sent());
        assert_little_waste(&file, MB);
    });
}

#[test]
fn announced_mirrors_need_a_checksum_over_https() {
    run(async {
        let names = ["origin.test", "mirror.test", "other.test"];
        let (t, [origin, mirror, other]) = network(names, patch(|_| {})).await;
        let copy = mirror.server.mount("/a.bin", slow(3 * MB));
        origin.server.mount("/a.bin", announcing(&[&mirror]));
        let id = t.add(origin.url("/a.bin")).await;
        t.wait(id, "both sources", |info| info.sources == 2).await;
        assert!(t.delivers(id, content()).await.verified);
        assert!(shares(&t, id, content())[1] > 4 * MB);
        assert_anonymous(&copy);

        // Without a checksum, with a weak one, and with one that anybody could have changed.
        let before = copy.hits().len();
        let link = format!("<{}>; rel=duplicate", mirror.url("/a.bin"));
        let plain = slow(12 * MB).header("Link", &link);
        other.server.mount("/none", plain.clone());
        other.server.mount("/weak", plain.clone().header("Digest", "MD5=nhB9nTcrtoJr2B01QqQZ1g=="));
        let http = t.server.mount("/http", plain.digest());
        for (url, is_damaged) in
            [(other.url("/none"), false), (other.url("/weak"), true), (http.url(), false)]
        {
            let id = t.add(url.clone()).await;
            t.wait(id, "progress", |info| info.downloaded > 12 * MB).await;
            let source = t.source(id, "mirror.test");
            assert!(source.note.unwrap().contains("SHA-256"), "{url}");
            let end = t.wait(id, "the end", |info| info.state.is_finished()).await;
            assert_eq!(end.state == DownloadState::Failed, is_damaged, "{url}");
        }
        assert_eq!(copy.hits().len(), before);
    });
}

#[test]
fn metalink_documents() {
    run(async {
        let names = ["origin.test", "mirror.test", "first.test", "second.test"];
        let (t, [origin, mirror, first, second]) = network(names, patch(|_| {})).await;
        let urls = [&first, &second].map(|host| {
            host.server.mount("/a.bin", slow(2 * MB));
            host.url("/a.bin")
        });
        mirror.server.mount("/a.bin", slow(2 * MB));
        let document = Resource::metalink("a.bin", content(), &urls);
        // MirrorBrain refers to the document, with http even in answers over HTTPS.
        origin.server.mount("/a.bin.meta4", document.clone());
        let link = "<http://origin.test/a.bin.meta4>; rel=describedby; type=\"application/metalink4+xml\"";
        let linking =
            origin.server.mount("/linking/a.bin", mirror.redirect_to("/a.bin").header("Link", link));
        // MirrorCache only sends it to those who ask for this type.
        let negotiating =
            mirror.redirect_to("/a.bin").header("Vary", "Accept, Country").hook(move |request, resource| {
                if request.header("accept").is_some_and(|accept| accept.contains("metalink4+xml")) {
                    *resource = document.clone();
                }
            });
        let negotiating = origin.server.mount("/negotiating/a.bin", negotiating);
        for (path, file) in [("/linking/a.bin", linking), ("/negotiating/a.bin", negotiating)] {
            let id = t.add(origin.url(path)).await;
            t.wait(id, "all sources", |info| info.sources == 3).await;
            assert!(t.delivers(id, content()).await.verified, "{path}");
            assert!(shares(&t, id, content()).iter().all(|&share| share > MB));
            assert_anonymous(&file);
        }
    });
}

/// The checksum reveals it at the end. Only what came from the mirror is fetched again.
#[test]
fn a_mirror_that_sends_damaged_data() {
    run(async {
        let names = ["origin.test", "corrupt.test", "honest.test"];
        let (mut t, [origin, corrupt, honest]) = network(names, patch(|_| {})).await;
        let file = origin.server.mount("/a.bin", announcing(&[&corrupt, &honest]));
        let bad = corrupt.server.mount("/a.bin", slow(3 * MB).damage(0..SIZE));
        honest.server.mount("/a.bin", slow(3 * MB));
        let id = t.add(origin.url("/a.bin")).await;
        t.wait(id, "the corrupt mirror", |info| info.sources == 3).await;
        t.state(id, DownloadState::Checking).await;
        assert_eq!(t.files(), ["a.bin.part"]);
        t.wait(id, "the repair", |info| info.state == DownloadState::Downloading).await;
        let missing = SIZE - t.get(id).downloaded;
        assert!(missing > 2 * MB && missing < SIZE, "{missing} bytes to fetch again");
        assert!(t.refused(id, "corrupt.test").await.contains("checksum"));

        // That is still known to the next engine.
        t.restart().await;
        let requests = bad.hits().len();
        assert!(t.delivers(id, content()).await.verified);
        assert_eq!(bad.hits().len(), requests);
        assert_eq!(shares(&t, id, content()), [SIZE, 0, 0]);
        assert_little_waste(&file, 2 * MB);
        assert_eq!(t.files(), ["a.bin"]);
    });
}

#[test]
fn a_file_that_is_damaged_at_the_origin_too() {
    run(async {
        let (t, [origin, mirror]) = network(["origin.test", "mirror.test"], patch(|_| {})).await;
        let file = origin.server.mount("/a.bin", announcing(&[&mirror]).damage(0..10));
        mirror.server.mount("/a.bin", slow(3 * MB));
        let id = t.add(origin.url("/a.bin")).await;
        t.wait(id, "both sources", |info| info.sources == 2).await;
        assert!(t.failed(id).await.error.unwrap().contains("SHA-256"));
        assert!(t.files().is_empty());
        // Everything once from the origin, but no more than that.
        assert_little_waste(&file, 2 * MB);
    });
}

#[test]
fn mirrors_that_die_or_fall_silent() {
    run(async {
        let names = ["origin.test", "dying.test", "silent.test"];
        let (t, [origin, dying, silent]) = network(names, patch(|s| s.max_retries = Some(1))).await;
        let content = content_for("/a.bin", 40 * MB);
        let slow = |speed| Resource::new(content).bandwidth(speed);
        origin.server.mount("/a.bin", slow(4 * MB));
        dying.server.mount("/a.bin", slow(2 * MB));
        let falls_silent = slow(2 * MB).hook(move |request, resource| {
            // After the comparison with the origin.
            let is_large =
                request.range().is_some_and(|(start, end)| end.is_some_and(|end| end - start > MB));
            if is_large {
                *resource = resource.clone().stall_after(500 * KB, 1);
            }
        });
        silent.server.mount("/a.bin", falls_silent);
        let mirrors = [&dying, &silent].map(|host| host.url("/a.bin"));
        let id = t.add_request(mirrored(origin.url("/a.bin"), &mirrors)).await;
        t.wait(id, "all sources", |info| info.sources == 3).await;
        dying.server.set_offline(true);
        t.refused(id, "dying.test").await;
        eventually("the verdict", || {
            matches!(t.source(id, "silent.test").state, SourceState::Slow | SourceState::Failed)
        })
        .await;
        t.delivers(id, content).await;
    });
}

#[test]
fn a_slow_mirror_is_given_up() {
    run(async {
        let (t, [origin, mirror]) = network(["origin.test", "mirror.test"], patch(|_| {})).await;
        origin.server.mount("/a.bin", Resource::new(content()).throttle(300 * KB));
        mirror.server.mount("/a.bin", Resource::new(content()).throttle(28 * KB));
        let id = t.add_request(mirrored(origin.url("/a.bin"), &[mirror.url("/a.bin")])).await;
        t.wait(id, "both sources", |info| info.sources == 2).await;
        eventually("the verdict", || t.source(id, "mirror.test").state == SourceState::Slow).await;
        assert!(t.source(id, "mirror.test").note.unwrap().contains("slower"));
        t.wait(id, "all connections at the origin", |info| info.connections == 8 && info.sources == 1).await;
        t.delivers(id, content()).await;
    });
}

#[test]
fn an_origin_that_dies_while_mirrors_live() {
    run(async {
        let settings = patch(|s| s.max_retries = Some(1));
        let (mut t, [origin, mirror]) = network(["origin.test", "mirror.test"], settings).await;
        origin.server.mount("/a.bin", announcing(&[&mirror]));
        mirror.server.mount("/a.bin", slow(2 * MB));
        let id = t.add(origin.url("/a.bin")).await;
        t.wait(id, "both sources", |info| info.sources == 2 && info.downloaded > 4 * MB).await;
        origin.server.set_offline(true);
        t.wait(id, "progress without the origin", |info| info.downloaded > 14 * MB).await;
        eventually("the verdict", || t.get(id).sources == 1 && t.source(id, "origin.test").note.is_some())
            .await;

        // Also right from the start of the next engine, where nobody has heard from the origin.
        t.restart().await;
        mirror.server.cut_connections();
        assert!(t.delivers(id, content()).await.verified);
    });
}

#[test]
fn an_origin_without_an_answer_does_not_stop_the_mirrors() {
    run(async {
        let (t, [origin, mirror]) = network(["origin.test", "mirror.test"], patch(|_| {})).await;
        let file = origin.server.mount("/a.bin", slow(4 * MB));
        mirror.server.mount("/a.bin", slow(8 * MB));
        let id = t.add_request(mirrored(origin.url("/a.bin"), &[mirror.url("/a.bin")])).await;
        t.wait(id, "both sources", |info| info.sources == 2 && info.downloaded > 8 * MB).await;
        t.engine.pause(id).await.unwrap();
        file.update(|resource| resource.delay = Duration::from_secs(60));
        t.engine.resume(id).await.unwrap();
        t.delivers(id, content()).await;
    });
}

/// All of them stop at the same time, as when the network is gone.
#[test]
fn every_source_mix_survives_a_restart() {
    run(async {
        let names = ["origin.test", "first.test", "second.test"];
        let (mut t, [origin, first, second]) = network(names, patch(|_| {})).await;
        let file = origin.server.mount("/a.bin", announcing(&[&first]));
        let copies = [&first, &second].map(|host| host.server.mount("/a.bin", slow(2 * MB)));
        let id = t.add_request(mirrored(origin.url("/a.bin"), &[second.url("/a.bin")])).await;
        for step in 1..4 {
            t.wait(id, "all sources", |info| info.sources == 3 && info.downloaded > step * 4 * MB).await;
            if step == 2 {
                t.engine.pause(id).await.unwrap();
                let parts = shares_so_far(&t, id);
                assert!(parts.iter().all(|&part| part > 0), "{parts:?}");
                t.engine.resume(id).await.unwrap();
            } else {
                t.restart().await;
            }
        }
        assert!(t.delivers(id, content()).await.verified);
        assert!(shares(&t, id, content()).iter().all(|&share| share > 2 * MB));
        let sent = file.sent() + copies.iter().map(|copy| copy.sent()).sum::<u64>();
        assert!(sent < SIZE + 6 * MB, "{sent} bytes sent");
    });
}

fn shares_so_far(t: &Fixture, id: u64) -> Vec<u64> {
    t.engine.details(id).unwrap().sources.iter().map(|source| source.downloaded).collect()
}

#[test]
fn a_new_version_at_the_origin_leaves_nothing_of_the_old_one() {
    run(async {
        let (t, [origin, mirror]) = network(["origin.test", "mirror.test"], patch(|_| {})).await;
        let file = origin.server.mount("/a.bin", announcing(&[&mirror]));
        mirror.server.mount("/a.bin", slow(3 * MB));
        let id = t.add(origin.url("/a.bin")).await;
        t.wait(id, "both sources", |info| info.sources == 2 && info.downloaded > 6 * MB).await;
        let new = Content::new(3, SIZE);
        file.update(|resource| *resource = Resource::new(new).digest());
        file.cut_connections();
        assert!(t.delivers(id, new).await.verified);
    });
}

const SECRET: &str = "topsecret";

#[test]
fn mirrors_learn_nothing_about_the_user() {
    run(async {
        let (t, [origin, given, announced]) =
            network(["origin.test", "given.test", "announced.test"], patch(|_| {})).await;
        origin.server.mount("/a.bin", announcing(&[&announced]).require("Cookie", SECRET));
        let copy = given.server.mount("/a.bin", slow(3 * MB));
        let elsewhere = given.server.mount("/link", Resource::redirect(302, "/a.bin"));
        let stranger = announced.server.mount("/a.bin", slow(3 * MB));
        let id = t
            .add_request(request(origin.url("/a.bin"), |r| {
                r.mirrors = vec![given.url("/link")];
                r.cookies = Some(SECRET.into());
                r.referrer = Some(format!("https://origin.test/{SECRET}"));
                r.user_agent = Some(SECRET.into());
                r.headers =
                    [("Authorization", SECRET), ("X-Key", SECRET)].map(|(a, b)| (a.into(), b.into())).into();
            }))
            .await;
        t.wait(id, "the given mirror", |info| info.sources == 2).await;
        t.delivers(id, content()).await;
        for file in [&copy, &elsewhere] {
            assert!(!file.hits().is_empty());
            assert_anonymous(file);
        }
        // With credentials, nobody else may know about the file.
        assert!(stranger.hits().is_empty());
        assert!(t.source(id, "announced.test").downloaded == 0);
    });
}

#[test]
fn strangers_must_not_send_us_into_the_local_network() {
    run(async {
        let names = ["origin.test", "private.test", "redirecting.test", "private.origin.test"];
        let (t, [origin, private, redirecting, private_origin]) = network(names, patch(|_| {})).await;
        let hidden = private.server.mount("/a.bin", slow(3 * MB));
        redirecting.server.mount("/a.bin", private.redirect_to("/a.bin"));
        origin.server.mount("/a.bin", announcing(&[&private]));
        let id = t.add(origin.url("/a.bin")).await;
        assert!(t.refused(id, "private.test").await.contains("local network"));
        t.delivers(id, content()).await;
        assert!(hidden.hits().is_empty());

        // Those who are there themselves may.
        private_origin.server.mount("/a.bin", announcing(&[&private]));
        let id = t.add(private_origin.url("/a.bin")).await;
        t.wait(id, "both sources", |info| info.sources == 2).await;
        t.delivers(id, content()).await;

        // And so may the user.
        origin.server.mount("/b.bin", slow(3 * MB));
        let id = t.add_request(mirrored(origin.url("/b.bin"), &[private.url("/a.bin")])).await;
        t.wait(id, "both sources", |info| info.sources == 2).await;
        t.engine.cancel(id).await.unwrap();
    });
}

#[test]
fn switching_mirrors_off() {
    run(async {
        let names = ["origin.test", "given.test", "announced.test"];
        let (t, [origin, given, announced]) = network(names, patch(|s| s.use_mirrors = Some(false))).await;
        let content = content_for("/a.bin", 40 * MB);
        let link = format!("<{}>; rel=duplicate", announced.url("/a.bin"));
        let file = Resource::new(content).bandwidth(3 * MB).digest().header("Link", &link);
        origin.server.mount("/a.bin", file);
        given.server.mount("/a.bin", Resource::new(content).bandwidth(2 * MB));
        let stranger = announced.server.mount("/a.bin", Resource::new(content).bandwidth(2 * MB));
        let id = t.add_request(mirrored(origin.url("/a.bin"), &[given.url("/a.bin")])).await;
        t.wait(id, "the given mirror", |info| info.sources == 2 && info.downloaded > 5 * MB).await;
        assert!(stranger.hits().is_empty());

        t.engine.update_settings(patch(|s| s.use_mirrors = Some(true))).await.unwrap();
        t.wait(id, "all sources", |info| info.sources == 3).await;
        t.engine.update_settings(patch(|s| s.use_mirrors = Some(false))).await.unwrap();
        eventually("the end of its connections", || stranger.active() == 0).await;
        assert!(t.source(id, "announced.test").note.unwrap().contains("switched off"));
        let requests = stranger.hits().len();
        t.delivers(id, content).await;
        assert_eq!(stranger.hits().len(), requests);
    });
}

/// Nobody may wait for mirrors that are not going to be asked.
#[test]
fn a_dead_origin_with_mirrors_switched_off() {
    run(async {
        let settings = patch(|s| s.max_retries = Some(1));
        let (mut t, [origin, mirror]) = network(["origin.test", "mirror.test"], settings).await;
        origin.server.mount("/a.bin", announcing(&[&mirror]));
        mirror.server.mount("/a.bin", slow(2 * MB));
        let id = t.add(origin.url("/a.bin")).await;
        t.wait(id, "both sources", |info| info.sources == 2 && info.downloaded > 4 * MB).await;
        t.engine.update_settings(patch(|s| s.use_mirrors = Some(false))).await.unwrap();
        origin.server.set_offline(true);
        t.failed(id).await;
        t.restart().await;
        t.engine.resume(id).await.unwrap();
        t.failed(id).await;

        t.engine.update_settings(patch(|s| s.use_mirrors = Some(true))).await.unwrap();
        t.engine.resume(id).await.unwrap();
        assert!(t.delivers(id, content()).await.verified);
    });
}

#[test]
fn unacceptable_mirrors() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", MB);
        for mirror in ["nonsense", "sftp://example.com/a", "https://user:password@example.com/a"] {
            let error = t.engine.add(mirrored(file.url(), &[mirror.to_owned()])).await.unwrap_err();
            assert!(matches!(error, Error::Invalid(_)), "{mirror}: {error:?}");
        }
        // Itself, twice the same, nothing: no reason to complain.
        let mirrors = [file.url(), t.server.url("/b"), t.server.url("/b"), String::new()];
        let id = t.add_request(mirrored(file.url(), &mirrors)).await;
        assert_eq!(t.engine.details(id).unwrap().sources.len(), 2);
        t.delivers(id, file.content()).await;
    });
}

/// With a single connection there is nothing to share, but the mirror still helps out.
#[test]
fn one_connection_uses_one_source() {
    run(async {
        let settings = patch(|s| s.connections = Some(1));
        let (t, [origin, mirror]) = network(["origin.test", "mirror.test"], settings).await;
        origin.server.mount("/a.bin", slow(6 * MB));
        mirror.server.mount("/a.bin", slow(6 * MB));
        let id = t.add_request(mirrored(origin.url("/a.bin"), &[mirror.url("/a.bin")])).await;
        t.wait(id, "progress", |info| info.downloaded > 8 * MB).await;
        sleep(Duration::from_millis(100)).await;
        assert!(t.get(id).connections <= 1 && t.source(id, "mirror.test").downloaded == 0);
        origin.server.set_offline(true);
        t.delivers(id, content()).await;
    });
}

/// Its connections must not take the places of better ones while they wait for an answer.
#[test]
fn an_origin_that_hardly_responds_makes_room() {
    run(async {
        let (t, [origin, mirror]) = network(["origin.test", "mirror.test"], patch(|_| {})).await;
        let content = content_for("/a.bin", 60 * MB);
        let requests = AtomicUsize::new(0);
        let sluggish = Resource::new(content).throttle(60 * KB).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) >= 4 {
                resource.delay = Duration::from_secs(9);
            }
        });
        let file = origin.server.mount(
            "/a.bin",
            sluggish.digest().header("Link", &format!("<{}>; rel=duplicate", mirror.url("/a.bin"))),
        );
        let copy = mirror.server.mount("/a.bin", Resource::new(content).throttle(1500 * KB));
        let id = t.add(origin.url("/a.bin")).await;
        t.wait(id, "the mirror to take over", |_| copy.active() >= 7).await;
        assert!(file.active() <= 1, "{} connections to the origin", file.active());
        assert!(t.get(id).downloaded < 30 * MB, "too late: {:#?}", t.get(id));
        t.delivers(id, content).await;
    });
}

/// Otherwise the damaged parts could not be told from the good ones.
#[test]
fn a_killed_engine_knows_what_came_from_mirrors() {
    run(async {
        let root = new_root();
        std::fs::create_dir(root.join("downloads")).unwrap();
        let server = TestServer::start().await;
        let file = server.mount("/a.bin", slow(3 * MB));
        let copy = server.mount("/copy.bin", slow(3 * MB).damage(0..SIZE));
        let first = Crashable::open(&root).await;
        let id = first
            .add(request(file.url(), |r| {
                r.mirrors = vec![copy.url()];
                r.checksum = Some(format!("sha256:{}", content().sha256()));
            }))
            .await;
        wait_on(&first.engine, id, "progress", |info| info.sources == 2 && info.downloaded > 14 * MB).await;
        first.crash().await;

        file.update(|resource| resource.bandwidth = 12 * MB);
        let engine = Engine::open(config(&root)).await.unwrap();
        let info = completed(&engine, id).await;
        assert!(info.verified);
        content().assert_file(&info.path());
        // What was on its way when the engine died, and a little for the repair.
        assert_little_waste(&file, 8 * MB);
        assert!(copy.sent() > 2 * MB);
    });
}
