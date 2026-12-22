//! Comparing the finished file with a checksum.

use std::fs;

use ldm_engine::types::{AddRequest, DownloadState, EngineEvent};
use ldm_engine::{Engine, Error};
use ldm_testserver::{Content, Ranges, Resource, TestServer, content_for};
use md5::{Digest, Md5};

use crate::support::*;

/// Large enough for a check that takes a while, even with an optimized engine.
const LARGE: u64 = 200 * MB;

fn sha256(content: Content) -> String {
    format!("sha256:{}", content.sha256())
}

fn md5(content: Content) -> String {
    let mut hasher = Md5::new();
    let mut position = 0;
    while position < content.size {
        let slice = content.slice(position);
        hasher.update(slice);
        position += slice.len() as u64;
    }
    hasher.finalize().iter().fold("md5:".to_owned(), |text, byte| format!("{text}{byte:02x}"))
}

fn with_checksum(url: impl Into<String>, checksum: impl Into<String>) -> AddRequest {
    request(url, |r| r.checksum = Some(checksum.into()))
}

#[test]
fn a_file_that_matches_is_marked() {
    run(async {
        let t = Fixture::new().await;
        for (path, checksum) in [("/a.bin", sha256 as fn(Content) -> String), ("/b.bin", md5)] {
            let file = t.server.file(path, 8 * MB);
            let checksum = checksum(file.content());
            let id = t.add_request(with_checksum(file.url(), checksum.to_uppercase())).await;
            assert!(t.delivers(id, file.content()).await.verified);
            assert_eq!(t.engine.details(id).unwrap().checksum, Some(checksum));
        }
        let plain = t.server.file("/c.bin", MB);
        let id = t.add(plain.url()).await;
        assert!(!t.delivers(id, plain.content()).await.verified);
        assert_eq!(t.engine.details(id).unwrap().checksum, None);
    });
}

#[test]
fn files_without_ranges_or_length_are_checked_too() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 3 * MB);
        t.server.mount("/plain", Resource::new(content).ranges(Ranges::No));
        t.server.mount("/open", Resource::new(content).unknown_length(ldm_testserver::Framing::Chunked));
        t.server.file("/empty", 0);
        for (path, content) in [("/plain", content), ("/open", content), ("/empty", Content::new(1, 0))] {
            let id = t.add_request(with_checksum(t.server.url(path), sha256(content))).await;
            assert!(t.delivers(id, content).await.verified, "{path}");
        }
    });
}

fn base64(content: Content) -> String {
    let hash = content.sha256();
    let bytes = (0..32).map(|i| u8::from_str_radix(&hash[2 * i..2 * i + 2], 16).unwrap());
    let bits: String = bytes.map(|byte| format!("{byte:08b}")).collect::<String>() + "00";
    let digit = |i: usize| usize::from_str_radix(&bits[6 * i..6 * i + 6], 2).unwrap();
    let alphabet: Vec<char> = ('A'..='Z').chain('a'..='z').chain('0'..='9').chain(['+', '/']).collect();
    (0..43).map(|i| alphabet[digit(i)]).chain(['=']).collect()
}

#[test]
fn servers_that_publish_a_checksum() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 4 * MB);
        let (digest, repr_digest) =
            (format!("SHA-256={}", base64(content)), format!("sha-256=:{}:", base64(content)));
        let plain = t.server.mount("/plain", Resource::new(content));
        t.server.mount("/digest", Resource::new(content).header("Digest", &digest));
        t.server.mount("/repr", Resource::new(content).header("Repr-Digest", &repr_digest));
        t.server.mount("/redirect", Resource::redirect(302, plain.url()).header("Digest", &digest));
        for path in ["/digest", "/repr", "/redirect"] {
            let id = t.add(t.server.url(path)).await;
            assert!(t.delivers(id, content).await.verified, "{path}");
            assert_eq!(t.engine.details(id).unwrap().checksum, Some(sha256(content)));
        }

        // Of the text in the redirect, not of the file.
        t.server.mount("/text", Resource::redirect(302, plain.url()).header("Repr-Digest", "sha-256=:AAAA:"));
        let id = t.add(t.server.url("/text")).await;
        assert!(!t.delivers(id, content).await.verified);

        let other = Resource::new(Content::new(9, 4 * MB)).header("Digest", &digest);
        let id = t.add(t.server.mount("/other", other).url()).await;
        assert!(t.failed(id).await.error.unwrap().contains("SHA-256"));
    });
}

/// It belongs to one version of the file. That of the user belongs to the file that they want.
#[test]
fn a_new_version_has_another_checksum() {
    run(async {
        let t = Fixture::new().await;
        let (old, new) = (Content::new(1, 8 * MB), Content::new(2, 8 * MB));
        let labelled =
            |content| Resource::new(content).header("Digest", &format!("SHA-256={}", base64(content)));
        let file = t.server.mount("/a.bin", labelled(old).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 3 * MB).await;
        t.engine.pause(id).await.unwrap();
        file.update(|resource| *resource = labelled(new));
        t.engine.resume(id).await.unwrap();
        assert!(t.delivers(id, new).await.verified);

        file.update(|resource| *resource = Resource::new(new));
        let id = t.add_request(with_checksum(file.url(), sha256(old))).await;
        t.failed(id).await;
    });
}

#[test]
fn nonsense_is_rejected_at_once() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", MB);
        let short = &sha256(file.content())[..70];
        for (checksum, hint) in
            [("hello", "sha256:"), (short, "64"), ("sha256:", "64"), ("crc32:1", "sha256:")]
        {
            let error = t.engine.add(with_checksum(file.url(), checksum)).await.unwrap_err();
            assert!(matches!(&error, Error::Invalid(message) if message.contains(hint)), "{error:?}");
        }
        assert!(t.engine.list().is_empty() && file.hits().is_empty());
        let id = t.add_request(with_checksum(file.url(), " ")).await;
        assert!(!t.delivers(id, file.content()).await.verified);
    });
}

/// Nothing may be left that somebody could take for the file.
#[test]
fn a_mismatch_fails_and_a_retry_starts_from_zero() {
    run(async {
        let mut t = Fixture::new().await;
        let (wrong, right) = (Content::new(1, 6 * MB), Content::new(2, 6 * MB));
        let file = t.server.mount("/a.bin", Resource::new(wrong));
        let id = t.add_request(with_checksum(file.url(), sha256(right))).await;
        let failed = t.failed(id).await;
        assert!(failed.error.unwrap().contains("SHA-256"));
        assert_eq!((failed.downloaded, failed.verified), (0, false));
        assert!(t.files().is_empty(), "{:?}", t.files());

        t.restart().await;
        assert_eq!(t.get(id).state, DownloadState::Failed);
        t.engine.resume(id).await.unwrap();
        t.failed(id).await;
        assert_eq!(file.hits().iter().filter(|hit| hit.offset == 0).count(), 2);

        file.replace(right);
        t.engine.resume(id).await.unwrap();
        assert!(t.delivers(id, right).await.verified);
        assert_eq!(t.files(), ["a.bin"]);
    });
}

#[test]
fn checking_shows_progress_and_can_be_paused() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", LARGE);
        let (_, mut events) = t.engine.subscribe();
        let id = t.add_request(with_checksum(file.url(), md5(file.content()))).await;
        t.state(id, DownloadState::Checking).await;
        t.wait(id, "a part of the check", |info| (MB..LARGE).contains(&info.downloaded)).await;
        assert_eq!(files_in(&t.downloads()), ["a.bin.part"]);
        let paused = t.engine.pause(id).await.unwrap();
        assert_eq!((paused.state, paused.downloaded), (DownloadState::Paused, LARGE));

        let sent = file.sent();
        t.engine.resume(id).await.unwrap();
        assert!(t.delivers(id, file.content()).await.verified);
        assert_eq!(file.sent(), sent, "fetched again");
        let mut shown = 0;
        while let Ok(event) = events.try_recv() {
            if let EngineEvent::Updated(info) = event
                && info.state == DownloadState::Checking
                && info.downloaded < LARGE
            {
                assert!(info.text.summary.starts_with("Checking"), "{}", info.text.summary);
                shown += 1;
            }
        }
        assert!(shown > 0);
    });
}

#[test]
fn an_engine_killed_while_checking_checks_again() {
    run(async {
        let root = new_root();
        fs::create_dir(root.join("downloads")).unwrap();
        let server = TestServer::start().await;
        let file = server.file("/a.bin", LARGE);
        let first = Crashable::open(&root).await;
        let id = first.add(with_checksum(file.url(), md5(file.content()))).await;
        wait_on(&first.engine, id, "checking", |info| info.state == DownloadState::Checking).await;
        first.crash().await;
        assert_eq!(files_in(&root.join("downloads")), ["a.bin.part"]);

        let sent = file.sent();
        let engine = Engine::open(config(&root)).await.unwrap();
        let info = completed(&engine, id).await;
        assert!(info.verified);
        file.content().assert_file(&info.path());
        assert_eq!(files_in(&root.join("downloads")), ["a.bin"]);
        assert_eq!(file.sent(), sent, "fetched again");
    });
}
