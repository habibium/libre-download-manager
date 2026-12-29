//! What the state directory reveals.

use std::fs;
use std::path::{Path, PathBuf};

use ldm_engine::Engine;
use ldm_engine::types::{AddRequest, DownloadState, EngineEvent};
use ldm_testserver::{Resource, TestServer, content_for};

use crate::support::*;

#[cfg(unix)]
mod access {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    pub fn is_private(path: &Path) -> bool {
        mode(path) == if path.is_dir() { 0o700 } else { 0o600 }
    }

    pub fn open_to_all(dir: &Path) {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!is_private(dir));
    }
}

#[cfg(windows)]
mod access {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, READ_CONTROL};

    pub fn is_private(path: &Path) -> bool {
        // Folders need the flag, and a mere look at the rights gets past the engine's lock.
        let mut options = OpenOptions::new();
        let file = options.access_mode(READ_CONTROL).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path);
        // Wine neither passes rights on to files nor drops those that a folder has inherited.
        ldm_windows::is_wine() || ldm_windows::security::is_private(&file.unwrap()).unwrap()
    }

    /// Nothing to do: administrators can read any new folder.
    pub fn open_to_all(_dir: &Path) {}
}

fn directories(dir: &Path) -> Vec<PathBuf> {
    let mut found = vec![dir.to_owned()];
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.append(&mut directories(&path));
        }
    }
    found
}

#[track_caller]
fn assert_private(state_dir: &Path) {
    for path in directories(state_dir).into_iter().chain(tree(state_dir)) {
        assert!(access::is_private(&path), "{}", path.display());
    }
}

fn secrets(url: String) -> AddRequest {
    request(url, |r| {
        r.cookies = Some("session=topsecret".into());
        r.headers = vec![("Authorization".into(), "Bearer topsecret".into())];
    })
}

fn mentions_secret(root: &Path) -> bool {
    tree(root).iter().any(|path| {
        // The engine may be replacing it right now.
        let bytes = fs::read(path).unwrap_or_default();
        bytes.windows(9).any(|window| window == b"topsecret")
    })
}

#[test]
fn only_the_user_can_read_it() {
    run(async {
        let root = new_root();
        let config = config(&root);
        // From an earlier version or created by hand.
        fs::create_dir(&config.state_dir).unwrap();
        access::open_to_all(&config.state_dir);
        let server = TestServer::start().await;
        let file = server.mount("/a.bin", Resource::new(content_for("/a.bin", 6 * MB)).throttle(500 * KB));
        let engine = Engine::open(config.clone()).await.unwrap();
        engine.update_settings(patch(|s| s.connections = Some(4))).await.unwrap();
        let id = engine.add(secrets(file.url())).await.unwrap().id;
        wait_on(&engine, id, "progress", |info| info.downloaded > MB).await;
        assert_private(&config.state_dir);
        engine.pause(id).await.unwrap();
        assert!(!tree(&config.state_dir).is_empty());
        assert_private(&config.state_dir);
        engine.shutdown().await;
        assert_private(&config.state_dir);
    });
}

#[test]
fn credentials_vanish_when_a_download_is_finished() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.mount("/a.bin", Resource::new(content_for("/a.bin", 6 * MB)).throttle(MB));
        let id = t.add_request(secrets(file.url())).await;
        t.progress(id, MB).await;
        assert!(!mentions_secret(&t.downloads()), "credentials beside the partial file");
        file.update(|resource| resource.throttle = 0);
        t.completed(id).await;
        eventually("erased credentials", || !mentions_secret(t.root())).await;

        let id = t.add_request(request(file.url(), |r| {
            *r = AddRequest { start_paused: true, ..secrets(file.url()) }
        }));
        let id = id.await;
        t.engine.remove(id, false).await.unwrap();
        assert!(!mentions_secret(t.root()));
    });
}

#[test]
fn credentials_never_appear_in_results() {
    run(async {
        let t = Fixture::new().await;
        let (_, mut events) = t.engine.subscribe();
        let resource = Resource::new(content_for("/a.bin", MB)).fail(403, u32::MAX);
        let id = t.add_request(secrets(t.server.mount("/a.bin", resource).url())).await;
        let info = t.failed(id).await;
        assert!(!format!("{info:?}").contains("topsecret"));
        while let Ok(event) = events.try_recv() {
            assert!(!format!("{event:?}").contains("topsecret"));
        }
    });
}

/// Whatever a client has heard of is known after the next start as well.
#[test]
fn an_end_right_before_the_shutdown() {
    run(async {
        let mut t = Fixture::new().await;
        for _ in 0..25 {
            let (_, mut events) = t.engine.subscribe();
            let id = t.add(t.server.url("/missing.bin")).await;
            // As soon as anybody can know.
            while !matches!(
                events.recv().await.unwrap(),
                EngineEvent::Updated(info) if info.state == DownloadState::Failed
            ) {}
            t.restart().await;
            let info = t.get(id);
            assert_eq!(info.state, DownloadState::Failed, "{info:#?}");
            t.engine.remove(id, false).await.unwrap();
        }
    });
}

/// The first versions kept them.
#[test]
fn old_secrets_go_with_the_first_start() {
    run(async {
        let mut t = Fixture::new().await;
        let file = t.server.file("/a.bin", KB);
        let done = t.add(file.url()).await;
        t.completed(done).await;
        let paused = t.add_request(request(file.url(), |r| r.start_paused = true)).await;
        t.engine.shutdown().await;
        t.drop_engine();
        let secret = file.url().replace("://", "://me:topsecret@");
        for id in [done, paused] {
            let path = t.state_dir().join(format!("downloads/{id}.json"));
            let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            if id == done {
                record["url"] = secret.clone().into();
            }
            record["headers"] = serde_json::json!([["Referer", secret]]);
            fs::write(&path, record.to_string()).unwrap();
        }
        assert!(mentions_secret(&t.state_dir()));
        t.reopen().await;
        assert!(!mentions_secret(&t.state_dir()));
        assert_eq!(t.get(done).url, file.url().replace("://", "://me@"));
        t.engine.resume(paused).await.unwrap();
        t.completed(paused).await;
        assert_eq!(file.hits().last().unwrap().header("referer"), Some(file.url().as_str()));
    });
}
