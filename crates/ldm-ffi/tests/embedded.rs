use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use ldm_engine::types::{Kind, Priority};
use ldm_ffi::{
    AddRequest, Config, DownloadState, Engine, EngineError, EngineEvent, EngineListener, SettingsChange,
};
use ldm_testserver::torrent::TestTorrent;
use ldm_testserver::{Content, TestServer};

struct Listener(Sender<EngineEvent>);

impl EngineListener for Listener {
    fn on_event(&self, event: EngineEvent) {
        let _ = self.0.send(event);
    }
}

fn open(root: &std::path::Path) -> (Arc<Engine>, Receiver<EngineEvent>) {
    let text = |name: &str| root.join(name).to_str().unwrap().to_owned();
    let config = Config {
        state_dir: text("state"),
        default_download_dir: text("Documents"),
        home: Some(root.to_str().unwrap().to_owned()),
        held: false,
        media: None,
    };
    let (events, received) = channel();
    (Engine::open(config, Arc::new(Listener(events))).unwrap(), received)
}

/// Polls like Kotlin and Swift do, without a Tokio runtime around it.
fn wait<T>(future: impl Future<Output = T>) -> T {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut context = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            std::task::Poll::Ready(value) => return value,
            std::task::Poll::Pending => std::thread::park(),
        }
    }
}

#[test]
fn an_app_downloads_a_file() {
    let server = TestServer::start_blocking();
    let file = server.file("/file.bin", 3_000_000);
    let root = tempfile::tempdir().unwrap();
    let (engine, events) = open(root.path());
    let next = || events.recv_timeout(Duration::from_secs(20)).expect("no event");

    let EngineEvent::Snapshot { downloads, settings, .. } = next() else { panic!("no snapshot first") };
    assert!(downloads.is_empty());
    assert_eq!(settings.download_dir, root.path().join("Documents").to_str().unwrap());

    let change = SettingsChange { connections: Some(4), ..SettingsChange::default() };
    assert_eq!(wait(engine.update_settings(change)).unwrap().connections, 4);

    let request = |url: String| AddRequest { url, ..AddRequest::default() };
    let refused = wait(engine.add(request("sftp://example.com/a".to_owned())));
    assert!(matches!(refused, Err(EngineError::Invalid { .. })));

    let id = wait(engine.add(request(file.url()))).unwrap().id;
    let done = loop {
        if let EngineEvent::Updated { download } = next()
            && download.state == DownloadState::Completed
        {
            break download;
        }
    };
    assert_eq!((done.id, done.fraction, done.can_resume), (id, Some(1.0), false));
    file.content().assert_file(done.path.as_ref());
    assert_eq!(wait(engine.set_priority(id, Priority::High)).unwrap().priority, Priority::High);
    assert_eq!(engine.details(id).unwrap().map.last(), Some(&100));
    assert_eq!(wait(engine.stats()).total_files, 1);

    wait(engine.shutdown());
    drop(engine);
    let (engine, _events) = open(root.path());
    assert_eq!(engine.get(id).unwrap().state, DownloadState::Completed);
    assert_eq!(engine.settings().connections, 4);
}

#[test]
fn an_app_looks_into_a_torrent_before_it_adds_it() {
    let root = tempfile::tempdir().unwrap();
    let (engine, _events) = open(root.path());
    // Nobody is asked for a private one, as it has no tracker.
    let files = [("a.bin", Content::new(1, 300_000)), ("b.bin", Content::new(2, 200_000))];
    let torrent = TestTorrent::folder("Things", &files).private().base64();
    let preview = wait(engine.inspect_torrent(None, Some(torrent.clone()))).unwrap();
    assert_eq!((preview.name.as_str(), preview.total, preview.files.len()), ("Things", 500_000, 2));
    let refused = wait(engine.inspect_torrent(Some("magnet:?dn=x".to_owned()), None));
    assert!(matches!(refused, Err(EngineError::Invalid { .. })));

    let request = AddRequest {
        torrent: Some(torrent),
        files: Some(vec![1]),
        start_paused: true,
        ..AddRequest::default()
    };
    let added = wait(engine.add(request)).unwrap();
    assert_eq!((added.kind, added.total), (Kind::Torrent, Some(200_000)));
    assert_eq!(wait(engine.select_files(added.id, vec![0, 1])).unwrap().total, Some(500_000));
    let details = engine.details(added.id).unwrap().torrent.unwrap();
    assert!(details.is_private && details.files.iter().all(|file| file.selected));
    wait(engine.resume(added.id)).unwrap();
    // The system does not continue torrents while the app is suspended.
    assert!(wait(engine.hand_over(1_000_000)).is_empty());
    wait(engine.remove(added.id, true)).unwrap();
    wait(engine.shutdown());
}

/// A script in the place of Python, which gets the newest copy of yt-dlp as its first argument.
#[test]
#[cfg(all(unix, feature = "videos"))]
fn an_app_brings_programs_for_videos_along() {
    use std::os::unix::fs::PermissionsExt;

    use ldm_engine::types::ToolOrigin;
    use ldm_ffi::MediaPrograms;

    let root = tempfile::tempdir().unwrap();
    let path = |name: &str| root.path().join(name).to_str().unwrap().to_owned();
    let script = "#!/bin/sh\n[ -f \"$1\" ] && [ \"$PYTHONHOME\" = /python ] || exit 1\n\
        case \"$*\" in *--version) echo 9999.01.01;; *) echo 'ERROR: Unsupported URL: x' >&2; exit 1;; esac\n";
    std::fs::write(path("python"), script).unwrap();
    std::fs::set_permissions(path("python"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(path("yt-dlp"), "code").unwrap();
    let config = Config {
        state_dir: path("state"),
        default_download_dir: path("Documents"),
        home: None,
        held: false,
        media: Some(MediaPrograms {
            yt_dlp: vec![path("python"), "{yt-dlp}".to_owned()],
            yt_dlp_file: Some(path("yt-dlp")),
            update_dir: Some(path("updates")),
            environment: [("PYTHONHOME".to_owned(), "/python".to_owned())].into(),
            ffmpeg: None,
            js_runtime: None,
        }),
    };
    let (events, _received) = channel();
    let engine = Engine::open(config, Arc::new(Listener(events))).unwrap();
    let tools = wait(engine.media_tools());
    assert!(tools.is_supported && tools.is_ready && tools.download_size == 0);
    assert_eq!(
        (tools.tools[0].origin, tools.tools[0].version.as_deref()),
        (ToolOrigin::Bundled, Some("9999.01.01"))
    );
    let error = wait(engine.inspect_media("https://fake.example/".to_owned(), Vec::new())).unwrap_err();
    assert!(matches!(error, EngineError::NoMedia { .. }), "{error}");
    wait(engine.shutdown());
}

#[test]
fn without_programs_there_are_no_videos() {
    let root = tempfile::tempdir().unwrap();
    let (engine, _events) = open(root.path());
    assert!(!wait(engine.media_tools()).is_supported);
    let error = wait(engine.inspect_media("https://fake.example/".to_owned(), Vec::new())).unwrap_err();
    assert!(matches!(error, EngineError::NoTools { .. }), "{error}");
    assert!(wait(engine.install_media_tools()).is_err());
}
