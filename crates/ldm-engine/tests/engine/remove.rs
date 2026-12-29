use ldm_engine::Error;
use ldm_engine::types::DownloadState;
use ldm_testserver::{Handle, Resource, content_for};

use crate::support::*;

fn slow_file(t: &Fixture) -> Handle {
    t.server.mount("/a.bin", Resource::new(content_for("/a.bin", 8 * MB)).throttle(MB))
}

#[test]
fn cancel_deletes_the_partial_data_and_keeps_the_entry() {
    run(async {
        let t = Fixture::new().await;
        let file = slow_file(&t);
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        let info = t.engine.cancel(id).await.unwrap();
        assert_eq!((info.state, info.downloaded), (DownloadState::Cancelled, 0));
        assert!(t.files().is_empty(), "{:?}", t.files());
        eventually("closed connections", || file.active() == 0).await;

        file.update(|resource| resource.throttle = 0);
        t.engine.resume(id).await.unwrap();
        t.delivers(id, file.content()).await;
        assert_eq!(t.files(), ["a.bin"]);
    });
}

#[test]
fn cancel_while_paused_or_failed() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_retries = Some(1))).await;
        let file = slow_file(&t);
        let paused = t.add(file.url()).await;
        t.progress(paused, MB).await;
        t.engine.pause(paused).await.unwrap();
        t.engine.cancel(paused).await.unwrap();
        assert!(t.files().is_empty(), "{:?}", t.files());

        let failed = t.add(file.url()).await;
        t.progress(failed, MB).await;
        t.server.set_offline(true);
        t.failed(failed).await;
        t.engine.cancel(failed).await.unwrap();
        assert!(t.files().is_empty(), "{:?}", t.files());
    });
}

#[test]
fn remove_forgets_everything_about_an_unfinished_download() {
    run(async {
        let mut t = Fixture::new().await;
        // Written once in a while, whatever happens.
        let state = |t: &Fixture| {
            let files = tree(&t.state_dir()).into_iter();
            files.filter(|path| !path.ends_with("statistics.json")).collect::<Vec<_>>()
        };
        let clean = state(&t);
        let file = slow_file(&t);
        for pause in [false, true] {
            let id = t.add(file.url()).await;
            t.progress(id, 2 * MB).await;
            if pause {
                t.engine.pause(id).await.unwrap();
            }
            t.engine.remove(id, false).await.unwrap();
            assert!(matches!(t.engine.get(id), Err(Error::NotFound(unknown)) if unknown == id));
            assert!(t.files().is_empty(), "{:?}", t.files());
            assert_eq!(state(&t), clean);
            eventually("closed connections", || file.active() == 0).await;
        }
        t.restart().await;
        assert!(t.engine.list().is_empty());
    });
}

#[test]
fn remove_a_finished_download() {
    run(async {
        let t = Fixture::new().await;
        let (kept, deleted) = (t.server.file("/kept.bin", MB), t.server.file("/deleted.bin", MB));
        let (keep, delete) = (t.add(kept.url()).await, t.add(deleted.url()).await);
        t.completed(keep).await;
        t.completed(delete).await;
        t.engine.remove(keep, false).await.unwrap();
        t.engine.remove(delete, true).await.unwrap();
        assert_eq!(t.files(), ["kept.bin"]);
        assert!(t.engine.list().is_empty());

        // The user was faster.
        let id = t.add(deleted.url()).await;
        std::fs::remove_file(t.completed(id).await.path()).unwrap();
        t.engine.remove(id, true).await.unwrap();
        assert!(t.engine.list().is_empty());
    });
}

/// Removing an unfinished download must not touch an unrelated file of the same name.
#[test]
fn remove_never_deletes_a_foreign_file() {
    run(async {
        let t = Fixture::new().await;
        let file = slow_file(&t);
        std::fs::write(t.downloads().join("a.bin"), "precious").unwrap();
        let id = t.add_request(request(file.url(), |r| r.start_paused = true)).await;
        t.engine.remove(id, true).await.unwrap();
        let id = t.add(file.url()).await;
        t.progress(id, MB).await;
        t.engine.remove(id, true).await.unwrap();
        assert_eq!(t.files(), ["a.bin"]);
        assert_eq!(std::fs::read(t.downloads().join("a.bin")).unwrap(), b"precious");
    });
}

#[test]
fn clear_finished_keeps_files_and_unfinished_downloads() {
    run(async {
        let mut t = Fixture::with(patch(|s| s.max_concurrent = Some(1))).await;
        let file = t.server.file("/done.bin", MB);
        let done = t.add(file.url()).await;
        t.completed(done).await;
        let failed = t.add(t.server.url("/missing.bin")).await;
        t.failed(failed).await;
        let slow = slow_file(&t);
        let cancelled = t.add_request(request(slow.url(), |r| r.start_paused = true)).await;
        t.engine.cancel(cancelled).await.unwrap();
        let running = t.add(slow.url()).await;
        let queued = t.add(slow.url()).await;
        let paused = t.add_request(request(slow.url(), |r| r.start_paused = true)).await;
        t.state(running, DownloadState::Downloading).await;

        t.engine.clear_finished().await.unwrap();
        let left = |t: &Fixture| t.engine.list().iter().map(|info| info.id).collect::<Vec<_>>();
        assert_eq!(left(&t), [running, queued, paused]);
        file.content().assert_file(&t.downloads().join("done.bin"));
        t.restart().await;
        assert_eq!(left(&t), [running, queued, paused]);
    });
}

#[test]
fn calls_that_make_no_sense() {
    run(async {
        let t = Fixture::new().await;
        let id = t.add(t.server.file("/a.bin", KB).url()).await;
        t.completed(id).await;
        for result in [t.engine.pause(id).await, t.engine.resume(id).await, t.engine.cancel(id).await] {
            assert!(matches!(result, Err(Error::WrongState(_))), "{result:?}");
        }
        assert_eq!(t.files(), ["a.bin"]);

        let unknown = id + 1000;
        let results = [
            t.engine.get(unknown),
            t.engine.pause(unknown).await,
            t.engine.resume(unknown).await,
            t.engine.cancel(unknown).await,
            t.engine.set_speed_limit(unknown, 5).await,
        ];
        for result in results {
            assert!(matches!(result, Err(Error::NotFound(missing)) if missing == unknown), "{result:?}");
        }
        assert!(matches!(t.engine.remove(unknown, true).await, Err(Error::NotFound(_))));
    });
}
