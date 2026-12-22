//! What the state directory reveals.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use ldm_engine::Engine;
use ldm_engine::types::AddRequest;
use ldm_testserver::{Resource, TestServer, content_for};

use crate::support::*;

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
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
    assert_eq!(mode(state_dir), 0o700);
    for dir in directories(state_dir) {
        assert_eq!(mode(&dir) & 0o077, 0, "{}", dir.display());
    }
    for file in tree(state_dir) {
        assert_eq!(mode(&file), 0o600, "{}", file.display());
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
        let bytes = fs::read(path).unwrap();
        bytes.windows(9).any(|window| window == b"topsecret")
    })
}

#[test]
fn only_the_user_can_read_it() {
    run(async {
        let root = tempfile::tempdir().unwrap();
        let config = config(root.path());
        // From an earlier version or created by hand.
        fs::create_dir(&config.state_dir).unwrap();
        fs::set_permissions(&config.state_dir, fs::Permissions::from_mode(0o755)).unwrap();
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
