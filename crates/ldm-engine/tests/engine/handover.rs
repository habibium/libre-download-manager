//! Another downloader, as on iOS, fetches pieces while the engine rests.

use std::fs;

use ldm_engine::types::DownloadState;
use ldm_engine::{Engine, FetchedPiece, HandOver, Piece};
use ldm_testserver::{Content, Etag, Handle, Ranges, Resource};

use crate::support::{FAST, Fixture, KB, MB, config, patch, request, run};

/// What a correct server and a careful downloader make of the order.
fn fetch(f: &Fixture, file: &Handle, order: &HandOver, piece: Piece) -> FetchedPiece {
    let content = file.content();
    let path = f.root().join(format!("piece-{}-{}", order.id, piece.start));
    fs::write(&path, content.bytes(piece.start, piece.end)).unwrap();
    let mut headers = vec![
        ("Content-Range".to_owned(), format!("bytes {}-{}/{}", piece.start, piece.end - 1, content.size)),
        ("Content-Type".to_owned(), "application/octet-stream".to_owned()),
    ];
    headers.extend(file.resource().etag_value().map(|etag| ("ETag".to_owned(), etag)));
    FetchedPiece { status: 206, headers, file: path }
}

async fn started(f: &Fixture, size: u64) -> (Handle, u64) {
    let file = f.server.mount("/file.bin", Resource::new(Content::new(7, size)).throttle(FAST / 4));
    let id = f.add(file.url()).await;
    f.progress(id, MB).await;
    (file, id)
}

fn total(pieces: &[Piece]) -> u64 {
    pieces.iter().map(|piece| piece.end - piece.start).sum()
}

#[test]
fn fetched_pieces_complete_the_file() {
    run(async {
        let f = Fixture::new().await;
        let (file, id) = started(&f, 20 * MB).await;

        let orders = f.engine.hand_over(3 * MB).await;
        let [order] = orders.as_slice() else { panic!("{} orders", orders.len()) };
        let info = f.get(id);
        assert_eq!((order.id, &order.url), (id, &file.url()));
        assert_eq!((info.state, info.connections, info.speed), (DownloadState::Downloading, 0, 0));
        assert!(order.pieces.iter().all(|piece| piece.end - piece.start <= 3 * MB));
        assert_eq!(total(&order.pieces), 20 * MB - info.downloaded);
        let etag = file.resource().etag_value().unwrap();
        assert!(order.headers.contains(&("If-Range".to_owned(), etag)));
        assert!(order.headers.iter().all(|(name, _)| !name.eq_ignore_ascii_case("range")));

        let (hits, mut downloaded) = (file.hits().len(), info.downloaded);
        for &piece in order.pieces.iter().rev() {
            let info = f.engine.take_back(id, fetch(&f, &file, order, piece)).await.unwrap();
            downloaded += piece.end - piece.start;
            assert_eq!(info.downloaded, downloaded);
        }
        f.engine.end_hand_over().await;
        f.delivers(id, file.content()).await;
        assert_eq!(file.hits().len(), hits, "nothing was left to request");
    });
}

#[test]
fn the_engine_fetches_what_did_not_come_back() {
    run(async {
        let mut f = Fixture::new().await;
        let (file, id) = started(&f, 20 * MB).await;
        let order = f.engine.hand_over(2 * MB).await.remove(0);

        // The system may end the app and start it again when it is done.
        f.restart().await;
        assert_eq!(f.get(id).state, DownloadState::Downloading);
        assert!(f.engine.hand_over(MB).await.is_empty(), "it is still handed over");
        for &piece in order.pieces.iter().step_by(2) {
            f.engine.take_back(id, fetch(&f, &file, &order, piece)).await.unwrap();
        }
        let before = file.sent();
        let missing = 20 * MB - f.get(id).downloaded;
        f.engine.end_hand_over().await;
        f.delivers(id, file.content()).await;
        assert!(file.sent() - before <= missing + 2 * MB, "fetched {} again", file.sent() - before);
    });
}

#[test]
fn unsuitable_answers_change_nothing() {
    run(async {
        let f = Fixture::new().await;
        let (file, id) = started(&f, 20 * MB).await;
        let order = f.engine.hand_over(2 * MB).await.remove(0);
        let before = f.get(id).downloaded;
        let piece = order.pieces[0];
        let good = || fetch(&f, &file, &order, piece);
        let set = |answer: &mut FetchedPiece, name: &str, value: &str| {
            answer.headers.retain(|(other, _)| !other.eq_ignore_ascii_case(name));
            answer.headers.push((name.to_owned(), value.to_owned()));
        };

        let mut expired = good();
        expired.status = 403;
        let mut whole_file = good();
        whole_file.status = 200;
        let mut other_version = good();
        set(&mut other_version, "etag", "\"other\"");
        let mut other_length = good();
        set(&mut other_length, "content-range", &format!("bytes {}-{}/99999999", piece.start, piece.end - 1));
        let mut beyond = good();
        set(&mut beyond, "content-range", &format!("bytes {}-{}/*", 20 * MB, 22 * MB - 1));
        let mut truncated = good();
        truncated.file = f.root().join("truncated");
        fs::write(&truncated.file, b"short").unwrap();
        let mut gone = good();
        gone.file = f.root().join("gone");
        for (what, answer) in [
            ("expired", expired),
            ("whole file", whole_file),
            ("other version", other_version),
            ("other length", other_length),
            ("beyond the end", beyond),
            ("truncated", truncated),
            ("gone", gone),
        ] {
            assert!(f.engine.take_back(id, answer).await.is_err(), "{what} was accepted");
            assert_eq!(f.get(id).downloaded, before, "{what}");
        }

        f.engine.end_hand_over().await;
        assert!(f.engine.take_back(id, good()).await.is_err(), "it is not handed over any more");
        f.delivers(id, file.content()).await;
    });
}

#[test]
fn some_downloads_stay_with_the_engine() {
    run(async {
        let f = Fixture::with(patch(|p| p.max_concurrent = Some(10))).await;
        let content = Content::new(7, 20 * MB);
        let slow = || Resource::new(content).throttle(FAST / 4);
        let no_ranges = f.server.mount("/a", slow().ranges(Ranges::No));
        let with_cookie = f.server.mount("/b", slow());
        let with_password = f.server.mount("/c", slow());
        let ids = [
            f.add(no_ranges.url()).await,
            f.add_request(request(with_cookie.url(), |r| r.cookies = Some("a=b".into()))).await,
            f.add(with_password.url().replace("http://", "http://user:secret@")).await,
        ];
        for id in ids {
            f.progress(id, MB).await;
        }
        assert!(f.engine.hand_over(MB).await.is_empty());
        for id in ids {
            f.delivers(id, content).await;
        }
    });
}

#[test]
fn handed_over_downloads_keep_their_place_and_obey() {
    run(async {
        let f = Fixture::with(patch(|p| p.max_concurrent = Some(2))).await;
        let content = Content::new(7, 20 * MB);
        let mount = |path: &str| f.server.mount(path, Resource::new(content).throttle(FAST / 4));
        let (first, second) = (f.add(mount("/1").url()).await, f.add(mount("/2").url()).await);
        let waiting = f.add(f.server.file("/3", 100 * KB).url()).await;
        f.progress(first, MB).await;
        f.progress(second, MB).await;
        assert_eq!(f.engine.hand_over(MB).await.len(), 2);
        assert_eq!(f.get(waiting).state, DownloadState::Queued);

        assert_eq!(f.engine.pause(first).await.unwrap().state, DownloadState::Paused);
        assert_eq!(f.engine.cancel(second).await.unwrap().state, DownloadState::Cancelled);
        f.engine.end_hand_over().await;
        f.completed(waiting).await;
        assert_eq!(f.get(first).state, DownloadState::Paused);
        assert_eq!(f.get(second).state, DownloadState::Cancelled);
        f.engine.resume(first).await.unwrap();
        f.delivers(first, content).await;
    });
}

/// iOS moves an app's folder with every update.
#[test]
fn downloads_survive_a_moved_home() {
    run(async {
        let f = Fixture::new().await;
        let file = f.server.mount(
            "/file.bin",
            Resource::new(Content::new(7, 20 * MB)).throttle(FAST / 4).etag(Etag::Strong),
        );
        let (old, new) = (f.root().join("old"), f.root().join("new"));
        let config = |home: &std::path::Path| {
            let mut config = config(home);
            config.home = Some(home.to_owned());
            config
        };
        fs::create_dir(&old).unwrap();
        let engine = Engine::open(config(&old)).await.unwrap();
        let id = engine.add(request(file.url(), |_| {})).await.unwrap().id;
        crate::support::wait_on(&engine, id, "progress", |info| info.downloaded >= 4 * MB).await;
        engine.shutdown().await;
        drop(engine);

        fs::rename(&old, &new).unwrap();
        let sent = file.sent();
        let engine = Engine::open(config(&new)).await.unwrap();
        assert_eq!(engine.settings().download_dir, new.join("downloads"));
        let info = crate::support::completed(&engine, id).await;
        assert_eq!(info.path(), new.join("downloads/file.bin"));
        file.content().assert_file(&info.path());
        assert!(file.sent() - sent < 17 * MB, "it started over");
    });
}

/// The system repeats the headers wherever it is sent, and the engine does not hear of that.
#[test]
fn others_hear_only_the_server_of_a_page() {
    run(async {
        let f = Fixture::new().await;
        let slow = Resource::new(Content::new(7, 40 * MB)).throttle(FAST / 4);
        let file = f.server.mount("/file.bin", slow);
        let page = f.server.url("/page?token=topsecret");
        let id = f.add_request(request(file.url(), |r| r.referrer = Some(page))).await;
        f.progress(id, MB).await;
        let orders = f.engine.hand_over(8 * MB).await;
        let referrer = orders[0].headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("referer"));
        assert_eq!(referrer.map(|(_, value)| value.clone()), Some(f.server.url("/")));
    });
}
