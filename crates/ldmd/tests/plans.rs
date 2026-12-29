//! What the engine does around downloads. Nothing in here can reach the power button: engines with a state
//! of their own only say what they would do.

mod support;

use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ldm_ipc::Notification;
use ldm_ipc::protocol::*;
use ldm_ipc::types::{
    AddRequest, DownloadState, EngineEvent, QueueMove, SettingsPatch, TimeWindow, WhenDone,
};
use ldm_testserver::{Resource, TestServer, content_for};
use support::*;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn change(client: &mut ldm_ipc::Client, change: impl FnOnce(&mut SettingsPatch)) {
    let mut patch = SettingsPatch::default();
    change(&mut patch);
    call::<UpdateSettings>(client, patch);
}

#[test]
fn planned_downloads_keep_the_engine_alive() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let file = server.file("/a.bin", KB);
    let mut daemon = home.start_with(&["--idle-exit", "1"]);
    let request = AddRequest { start_at: Some(now() + 5), ..AddRequest::new(file.url()) };
    let planned = call::<Add>(&mut daemon.client(), request);
    assert_eq!(planned.state, DownloadState::Queued);
    assert!(planned.text.status.starts_with("Starts at "), "{}", planned.text.status);
    thread::sleep(Duration::from_secs(3));
    assert!(file.hits().is_empty());
    daemon.assert_alive();
    eventually("the file", || home.downloads().join("a.bin").exists());
    assert!(daemon.wait().success(), "it leaves afterwards");
}

#[test]
fn status_and_countdown() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let daemon = home.start();
    let mut client = daemon.client();
    let mut subscription = daemon.client().subscribe().unwrap();
    let Notification::Snapshot(snapshot) = subscription.wait().unwrap() else { panic!("no snapshot") };
    assert_eq!(snapshot.status, Default::default());

    let status = call::<SetWhenDone>(&mut client, WhenDoneParams { action: WhenDone::ShutDown });
    let at = status.when_done_at.unwrap();
    assert!((now() + 50..=now() + 61).contains(&at));
    assert_eq!(subscription.wait().unwrap(), Notification::Event(EngineEvent::Status(status)));
    let slow = Resource::new(content_for("/a.bin", 8 * MB)).throttle(200 * KB);
    let id = add(&mut client, server.mount("/a.bin", slow).url());
    let status = loop {
        if let Notification::Event(EngineEvent::Status(status)) = subscription.wait().unwrap() {
            break status;
        }
    };
    assert_eq!((status.when_done, status.when_done_at), (WhenDone::ShutDown, None));
    call::<Cancel>(&mut client, Id { id });
    let status = call::<SetWhenDone>(&mut client, WhenDoneParams { action: WhenDone::Nothing });
    assert_eq!(status, Default::default());
}

#[test]
fn plans_over_the_api() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let daemon = home.start();
    let mut client = daemon.client();
    change(&mut client, |s| s.max_concurrent = Some(1));
    let slow = Resource::new(content_for("/slow.bin", 8 * MB)).throttle(200 * KB);
    let running = add(&mut client, server.mount("/slow.bin", slow).url());
    let queued = add(&mut client, server.file("/a.bin", KB).url());
    let moved = call::<MoveInQueue>(&mut client, MoveParams { id: queued, to: QueueMove::Last });
    assert_eq!((moved.id, moved.state), (queued, DownloadState::Queued));
    let params = MoveParams { id: running, to: QueueMove::First };
    assert_eq!(error_code::<MoveInQueue>(&mut client, params), error_code::WRONG_STATE);
    let later = StartAtParams { id: queued, start_at: Some(now() + 3600) };
    assert_eq!(call::<SetStartAt>(&mut client, later).start_at.map(|at| at > now()), Some(true));
    call::<SetStartAt>(&mut client, StartAtParams { id: queued, start_at: None });
    assert_eq!(error_code::<Unpack>(&mut client, Id { id: queued }), error_code::WRONG_STATE);

    // Whatever time it is here, one of these two is not now.
    let minute = |from: u16| TimeWindow { is_on: true, from, to: from + 1, ..TimeWindow::default() };
    for window in [minute(0), minute(12 * 60)] {
        change(&mut client, |s| s.download_hours = Some(window));
        if call::<Get>(&mut client, Id { id: queued }).text.status.starts_with("Waits until ") {
            break;
        }
    }
    let info = wait(&mut client, running, "the pause", |info| info.state == DownloadState::Queued);
    assert!(info.text.status.starts_with("Waits until "), "{}", info.text.status);
    let wrong = SettingsPatch {
        download_hours: Some(TimeWindow { days: 0, ..minute(0) }),
        ..SettingsPatch::default()
    };
    assert_eq!(error_code::<UpdateSettings>(&mut client, wrong), error_code::INVALID);
}

/// The regular engine does it, and none of a test.
#[test]
fn nothing_of_a_test_starts_at_login() {
    let home = Home::new();
    let daemon = home.start();
    change(&mut daemon.client(), |s| s.start_at_login = Some(true));
    thread::sleep(Duration::from_millis(1500));
    for folder in [".config", "Library/LaunchAgents"] {
        assert!(!home.path().join(folder).exists());
    }
}

#[cfg(unix)]
mod run_after {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::*;

    /// Writes down what it got, and which files it was left with.
    fn recorder(home: &Home) -> String {
        let program = home.path().join("my recorder");
        let script = "#!/bin/sh\nfolder=${0%/*}\nprintf '%s|' \"$@\" >> \"$folder/calls\"\necho >> \"$folder/calls\"\n\
                      [ -d /proc/self/fd ] && ls -l /proc/$$/fd > \"$folder/files\"\nexit 3\n";
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        program.to_str().unwrap().to_owned()
    }

    fn calls(home: &Home) -> Vec<String> {
        let calls = fs::read_to_string(home.path().join("calls")).unwrap_or_default();
        calls.lines().map(str::to_owned).collect()
    }

    fn open_files(home: &Home) -> Vec<String> {
        let files = fs::read_to_string(home.path().join("files")).unwrap_or_default();
        files.lines().filter_map(|line| Some(line.split_once(" -> ")?.1.to_owned())).collect()
    }

    /// What whoever started this test has left open, which everything that it starts gets as well.
    fn inherited() -> Vec<String> {
        let files = fs::read_dir("/proc/self/fd").into_iter().flatten().flatten();
        files.filter_map(|file| Some(fs::read_link(file.path()).ok()?.to_str()?.to_owned())).collect()
    }

    #[test]
    fn once_for_each_finished_download() {
        let inherited = inherited();
        let (home, server) = (Home::new(), TestServer::start_blocking());
        let mut daemon = home.start();
        let mut client = daemon.client();
        let program = recorder(&home);
        let command = [&program, "--file={file}", "{file}", "$HOME; `id`", ""].map(str::to_owned);
        change(&mut client, |s| s.run_after = Some(command.into()));

        // A name that a shell would do something with.
        let evil = "$(touch evil) && 'x' `id`;.bin";
        let resource =
            Resource::new(content_for("/a", KB)).disposition(format!("attachment; filename=\"{evil}\""));
        let id = add(&mut client, server.mount("/a", resource).url());
        let info = completed(&mut client, id);
        assert_eq!(info.filename, evil);
        let path = info.path();
        let path = path.to_str().unwrap();
        eventually("the call", || calls(&home).len() == 1);
        assert_eq!(calls(&home), [format!("--file={path}|{path}|$HOME; `id`||")]);
        eventually("the list of files", || {
            !Path::new("/proc/self/fd").exists() || !open_files(&home).is_empty()
        });
        for file in open_files(&home) {
            let is_own = file == "/dev/null" || file.ends_with("my recorder") || file.ends_with("/files");
            assert!(is_own || inherited.contains(&file), "it was left with {file}");
        }

        // Many at the same time, a failure, and one that is cancelled.
        let small: Vec<_> =
            (0..30).map(|index| add(&mut client, server.file(&format!("/{index}.bin"), KB).url())).collect();
        add(&mut client, server.url("/missing.bin"));
        let slow = Resource::new(content_for("/slow.bin", 8 * MB)).throttle(200 * KB);
        let slow = add(&mut client, server.mount("/slow.bin", slow).url());
        for id in small {
            completed(&mut client, id);
        }
        call::<Cancel>(&mut client, Id { id: slow });
        eventually("the calls", || calls(&home).len() == 31);
        // Nothing of the list counts again after a restart.
        call::<Shutdown>(&mut client, Empty {});
        daemon.wait();
        daemon = home.start();
        thread::sleep(Duration::from_millis(500));
        assert_eq!(calls(&home).len(), 31);
        daemon.assert_alive();
    }

    #[test]
    fn a_program_that_is_not_there() {
        let (home, server) = (Home::new(), TestServer::start_blocking());
        let mut daemon = home.start();
        let mut client = daemon.client();
        change(&mut client, |s| s.run_after = Some(vec!["/no/such/program".into(), "{file}".into()]));
        let id = add(&mut client, server.file("/a.bin", KB).url());
        assert_eq!(completed(&mut client, id).error, None);
        thread::sleep(Duration::from_millis(200));
        daemon.assert_alive();
        let wrong = SettingsPatch { run_after: Some(vec!["{file}".into()]), ..Default::default() };
        assert_eq!(error_code::<UpdateSettings>(&mut client, wrong), error_code::INVALID);
    }

    /// An archive counts once, after it is unpacked, however often that is done again.
    #[test]
    fn archives() {
        let (home, server) = (Home::new(), TestServer::start_blocking());
        let daemon = home.start();
        let mut client = daemon.client();
        let program = recorder(&home);
        change(&mut client, |s| {
            s.run_after = Some(vec![program, "{file}".into()]);
            s.unpack = Some(true);
            s.delete_unpacked = Some(true);
        });
        let archive = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ldm-archive/tests/data/info-zip.zip");
        let mut resource = Resource::html("").content_type("application/zip");
        resource.body = ldm_testserver::Body::Bytes(fs::read(archive).unwrap().into());
        let file = server.mount("/photos.zip", resource);
        let id = add(&mut client, file.url());
        let info = wait(&mut client, id, "the content", |info| info.unpacked.is_some());
        let folder = info.unpacked.unwrap();
        eventually("the call", || calls(&home).len() == 1);
        // The archive itself is gone.
        assert_eq!(calls(&home), [format!("{}|", folder.display())]);

        change(&mut client, |s| s.delete_unpacked = Some(false));
        let id = add(&mut client, file.url());
        wait(&mut client, id, "the content", |info| info.unpacked.is_some());
        eventually("the call", || calls(&home).len() == 2);
        call::<Unpack>(&mut client, Id { id });
        completed(&mut client, id);
        thread::sleep(Duration::from_millis(500));
        assert_eq!(calls(&home).len(), 2);
    }
}
