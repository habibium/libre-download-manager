use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use ldm_ffi::{
    AddRequest, Config, DownloadState, Engine, EngineError, EngineEvent, EngineListener, SettingsChange,
};
use ldm_testserver::TestServer;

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

    let EngineEvent::Snapshot { downloads, settings } = next() else { panic!("no snapshot first") };
    assert!(downloads.is_empty());
    assert_eq!(settings.download_dir, root.path().join("Documents").to_str().unwrap());

    let change = SettingsChange {
        download_dir: None,
        connections: Some(4),
        max_concurrent: None,
        speed_limit: None,
        max_retries: None,
    };
    assert_eq!(wait(engine.update_settings(change)).unwrap().connections, 4);

    let request = |url: String| AddRequest {
        url,
        directory: None,
        filename: None,
        headers: Vec::new(),
        cookies: None,
        referrer: None,
        user_agent: None,
        connections: None,
        speed_limit: 0,
        start_paused: false,
    };
    let refused = wait(engine.add(request("ftp://example.com/a".to_owned())));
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

    wait(engine.shutdown());
    drop(engine);
    let (engine, _events) = open(root.path());
    assert_eq!(engine.get(id).unwrap().state, DownloadState::Completed);
    assert_eq!(engine.settings().connections, 4);
}
