//! Runs the real `ldmd` binary.

mod support;

use std::collections::BTreeSet;
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use ldm_ipc::protocol::*;
use ldm_ipc::types::{AddRequest, DownloadState, EngineEvent, SettingsPatch};
use ldm_ipc::{Client, Notification};
use ldm_testserver::{Resource, TestServer, content_for, sha256_file};
use serde_json::{Value, json};
use support::*;

#[test]
fn basic_calls() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let daemon = home.start();
    let mut client = daemon.client();

    let info = call::<Info>(&mut client, Empty {});
    assert_eq!((info.protocol, info.pid), (PROTOCOL_VERSION, daemon.pid()));
    let settings = call::<GetSettings>(&mut client, Empty {});
    assert_eq!(settings.download_dir, home.downloads());
    let patch = SettingsPatch { max_concurrent: Some(5), ..Default::default() };
    assert_eq!(call::<UpdateSettings>(&mut client, patch).max_concurrent, 5);

    let small = server.file("/small.bin", MB);
    let slow = server.mount("/slow.bin", Resource::new(content_for("/slow.bin", 8 * MB)).throttle(200 * KB));
    let done = add(&mut client, small.url());
    let info = completed(&mut client, done);
    assert_eq!(info.path(), home.downloads().join("small.bin"));
    small.content().assert_file(&info.path());

    let id = add(&mut client, slow.url());
    let limited = call::<SetSpeedLimit>(&mut client, SpeedLimit { id, speed_limit: MB });
    assert_eq!(limited.speed_limit, MB);
    wait(&mut client, id, "progress", |info| info.downloaded > 200 * KB);
    assert_eq!(call::<Pause>(&mut client, Id { id }).state, DownloadState::Paused);
    call::<ResumeAll>(&mut client, Empty {});
    wait(&mut client, id, "transfer", |info| info.state == DownloadState::Downloading);
    call::<PauseAll>(&mut client, Empty {});
    assert!(call::<Resume>(&mut client, Id { id }).state != DownloadState::Paused);
    let ids: Vec<_> = call::<List>(&mut client, Empty {}).iter().map(|info| info.id).collect();
    assert_eq!(ids, [done, id]);
    assert_eq!(call::<Cancel>(&mut client, Id { id }).state, DownloadState::Cancelled);
    call::<ClearFinished>(&mut client, Empty {});
    assert!(call::<List>(&mut client, Empty {}).is_empty());
    assert_eq!(files_in(&home.downloads()), ["small.bin"]);

    let again = add(&mut client, small.url());
    completed(&mut client, again);
    call::<RemoveDownload>(&mut client, Remove { id: again, delete_file: true });
    assert_eq!(files_in(&home.downloads()), ["small.bin"]);
}

#[test]
fn errors() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let daemon = home.start();
    let mut client = daemon.client();
    assert_eq!(error_code::<Get>(&mut client, Id { id: 99 }), error_code::NOT_FOUND);
    assert_eq!(error_code::<Add>(&mut client, AddRequest::new("sftp://example.com/")), error_code::INVALID);
    let rejected = AddRequest { verify: true, ..AddRequest::new(server.url("/missing")) };
    assert_eq!(error_code::<Add>(&mut client, rejected), error_code::REJECTED);
    let id = add(&mut client, server.file("/a.bin", KB).url());
    completed(&mut client, id);
    assert_eq!(error_code::<Pause>(&mut client, Id { id }), error_code::WRONG_STATE);
    assert_eq!(call::<List>(&mut client, Empty {}).len(), 1);
}

#[test]
fn events() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let daemon = home.start();
    let mut client = daemon.client();
    let first = add(&mut client, server.file("/first.bin", KB).url());
    completed(&mut client, first);

    let mut subscription = daemon.client().subscribe().unwrap();
    let Notification::Snapshot(snapshot) = subscription.wait().unwrap() else { panic!("no snapshot") };
    assert_eq!(snapshot.downloads, call::<List>(&mut client, Empty {}));
    assert_eq!(snapshot.settings, call::<GetSettings>(&mut client, Empty {}));

    let id = add(&mut client, server.file("/second.bin", 5 * MB).url());
    let Notification::Event(EngineEvent::Added(info)) = subscription.wait().unwrap() else { panic!() };
    assert_eq!(info.id, id);
    let last = loop {
        match subscription.wait().unwrap() {
            Notification::Event(EngineEvent::Updated(info)) if info.state.is_finished() => break info,
            Notification::Event(EngineEvent::Updated(info)) => assert_eq!(info.id, id),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(last, call::<Get>(&mut client, Id { id }));
    assert_eq!(last.state, DownloadState::Completed);
    call::<RemoveDownload>(&mut client, Remove { id, delete_file: false });
    assert_eq!(subscription.wait().unwrap(), Notification::Event(EngineEvent::Removed(id)));
}

#[test]
fn a_killed_engine_continues() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let content = content_for("/a.bin", 16 * MB);
    let file = server.mount("/a.bin", Resource::new(content).throttle(500 * KB));
    let daemon = home.start();
    let mut client = daemon.client();
    set_connections(&mut client, 4);
    let id = add(&mut client, file.url());
    wait(&mut client, id, "progress", |info| info.downloaded > 9 * MB);
    daemon.kill();

    file.update(|resource| resource.throttle = FAST);
    let daemon = home.start();
    let mut client = daemon.client();
    let info = completed(&mut client, id);
    assert_eq!(sha256_file(&info.path()).unwrap(), content.sha256());
    assert_eq!(files_in(&home.downloads()), ["a.bin"]);
    // The state is saved every two seconds, in which this server sends 4 MB. Starting over
    // would send 9 MB more.
    assert!(file.sent() < content.size + 8 * MB, "sent {}", file.sent());
}

#[test]
fn progress_adds_up_over_several_kills() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let content = content_for("/a.bin", 60 * MB);
    let file = server.mount("/a.bin", Resource::new(content).throttle(500 * KB));
    let mut daemon = home.start();
    set_connections(&mut daemon.client(), 6);
    let id = add(&mut daemon.client(), file.url());
    let state = home.path().join(format!("state/downloads/{id}.json"));
    let saved_at = || state.metadata().and_then(|file| file.modified()).ok();
    let mut survived = 0;
    for is_long in [true, false, true, false, true] {
        let mut expected = survived;
        if is_long {
            let goal = survived + 3 * MB;
            expected = wait(&mut daemon.client(), id, "progress", |info| info.downloaded > goal).downloaded;
            // The next save may have begun before, but not the one after it.
            for _ in 0..2 {
                let before = saved_at();
                eventually("a save", || saved_at().is_some_and(|now| Some(now) != before));
            }
        } else {
            thread::sleep(Duration::from_millis(100));
        }
        daemon.kill();
        daemon = home.start();
        let now = call::<Get>(&mut daemon.client(), Id { id }).downloaded;
        assert!(now + MB >= expected, "went back from {expected} to {now}");
        survived = now;
    }
    file.update(|resource| resource.throttle = FAST);
    let info = completed(&mut daemon.client(), id);
    content.assert_file(&info.path());
    assert_eq!(files_in(&home.downloads()), ["a.bin"]);
    // Each kill costs what has arrived since the state was saved, which says more about the disk than
    // about the engine where syncing is slow.
    #[cfg(not(windows))]
    assert!(file.sent() < content.size + 10 * MB, "sent {}", file.sent());
}

/// Kills the engine as soon as another file, whose name ends in `suffix`, appears.
fn kill_when_a_file_appears(suffix: &str) {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let mut expected = Vec::new();
    for index in 0..20 {
        let file = server.file(&format!("/{index:02}.bin"), 100 * KB);
        let daemon = home.start();
        let id = add(&mut daemon.client(), file.url());
        let appeared = home.downloads().join(format!("{index:02}{suffix}"));
        let finished = home.downloads().join(format!("{index:02}.bin"));
        let start = Instant::now();
        // The partial file may be gone again before anybody has seen it.
        while !appeared.exists() && !finished.exists() {
            assert!(start.elapsed() < Duration::from_secs(20), "no file appeared");
            thread::yield_now();
        }
        daemon.kill();
        let info = completed(&mut home.start().client(), id);
        file.content().assert_file(&info.path());
        expected.push(format!("{index:02}.bin"));
        assert_eq!(files_in(&home.downloads()), expected);
    }
}

#[test]
fn a_kill_right_after_the_partial_file_was_created() {
    kill_when_a_file_appears(".bin.part");
}

#[test]
fn a_kill_right_after_the_final_name_was_taken() {
    kill_when_a_file_appears(".bin");
}

/// Small files, so that kills often hit the moment in which a file is created or renamed.
#[test]
fn kills_while_files_are_created_and_renamed() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let mut daemon = home.start();
    let patch = SettingsPatch { max_concurrent: Some(4), ..Default::default() };
    call::<UpdateSettings>(&mut daemon.client(), patch);
    let mut downloads = Vec::new();
    for index in 0..200 {
        let path = format!("/{index}.bin");
        let resource = Resource::new(content_for(&path, 50 * KB + index)).throttle(2 * MB);
        let file = server.mount(&path, resource);
        downloads.push((add(&mut daemon.client(), file.url()), file.content()));
    }
    for round in 0..50 {
        thread::sleep(Duration::from_millis(round * 7 % 40));
        daemon.kill();
        daemon = home.start();
    }
    let mut client = daemon.client();
    // Some were there at three kills in a row, and are paused for that.
    call::<ResumeAll>(&mut client, Empty {});
    for (id, content) in &downloads {
        content.assert_file(&completed(&mut client, *id).path());
    }
    let expected: BTreeSet<_> = (0..200).map(|index| format!("{index}.bin")).collect();
    let found = BTreeSet::from_iter(files_in(&home.downloads()));
    assert_eq!(found.symmetric_difference(&expected).collect::<Vec<_>>(), Vec::<&String>::new());
}

#[test]
fn a_kill_right_after_the_answer_loses_nothing() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let file = server.file("/a.bin", MB);
    let daemon = home.start();
    let info =
        call::<Add>(&mut daemon.client(), AddRequest { start_paused: true, ..AddRequest::new(file.url()) });
    daemon.kill();
    let daemon = home.start();
    let mut client = daemon.client();
    assert_eq!(call::<Get>(&mut client, Id { id: info.id }), info);
    call::<RemoveDownload>(&mut client, Remove { id: info.id, delete_file: false });
    daemon.kill();
    assert!(call::<List>(&mut home.start().client(), Empty {}).is_empty());
}

#[test]
fn a_second_engine_refuses_to_run() {
    let home = Home::new();
    let mut first = home.start();
    let mut second = home.command().spawn().unwrap();
    assert!(!wait_for_exit(&mut second).success());
    first.assert_alive();
    // Another socket does not make it safe: the state directory is the same.
    let mut third = home.command().env("LDM_SOCKET", home.address("other")).spawn().unwrap();
    assert!(!wait_for_exit(&mut third).success());
    first.assert_alive();
}

#[cfg(unix)]
#[test]
fn only_the_user_can_reach_it() {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};

    let home = Home::new();
    let paths = home.paths();
    fs::create_dir(paths.socket.parent().unwrap()).unwrap();
    fs::set_permissions(paths.socket.parent().unwrap(), fs::Permissions::from_mode(0o755)).unwrap();
    let _daemon = home.start();
    let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert!(fs::metadata(&paths.socket).unwrap().file_type().is_socket());
    assert_eq!(mode(paths.socket.as_path()), 0o600);
    assert_eq!(mode(paths.socket.parent().unwrap()), 0o700);
    assert_eq!(mode(paths.state_dir.as_path()), 0o700);
}

#[cfg(windows)]
#[test]
fn only_the_user_can_reach_it() {
    use std::os::windows::fs::OpenOptionsExt;

    let home = Home::new();
    let daemon = home.start();
    let _connected = daemon.client();
    let socket = home.paths().socket;
    let mut options = fs::OpenOptions::new();
    let mut pipe = options.read(true).write(true).open(&socket);
    // The engine may still be busy with the previous client.
    eventually("the pipe", || {
        if pipe.is_err() {
            pipe = options.open(&socket);
        }
        pipe.is_ok()
    });
    let pipe = pipe.unwrap();
    assert!(ldm_windows::security::is_private(&pipe).unwrap());
    assert!(ldm_windows::security::is_own(&pipe).unwrap());
    let backup_semantics = 0x0200_0000;
    let state = fs::OpenOptions::new().read(true).custom_flags(backup_semantics).open(home.paths().state_dir);
    // Wine keeps what the folder has inherited before.
    assert!(ldm_windows::is_wine() || ldm_windows::security::is_private(&state.unwrap()).unwrap());
}

fn code(answer: Option<Value>) -> Option<i64> {
    answer.and_then(|answer| answer["error"]["code"].as_i64())
}

#[test]
fn malformed_input() {
    let home = Home::new();
    let mut daemon = home.start();
    let cases: &[(&[u8], i64)] = &[
        (b"nonsense\n", error_code::PARSE),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1\n", error_code::PARSE),
        (b"\xff\xfe\x00\x01\n", error_code::PARSE),
        (b"[]\n", error_code::INVALID_REQUEST),
        (b"42\n", error_code::INVALID_REQUEST),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1}\n", error_code::INVALID_REQUEST),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"no.such\"}\n", error_code::METHOD_NOT_FOUND),
        (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"download.get\"}\n", error_code::INVALID_PARAMS),
        (
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"download.get\",\"params\":{\"id\":\"x\"}}\n",
            error_code::INVALID_PARAMS,
        ),
        (
            b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"download.get\",\"params\":{\"id\":-1}}\n",
            error_code::INVALID_PARAMS,
        ),
    ];
    for (input, expected) in cases {
        let mut raw = daemon.raw();
        raw.send(input).unwrap();
        assert_eq!(code(raw.receive()), Some(*expected), "{}", String::from_utf8_lossy(input));
    }
    let mut raw = daemon.raw();
    raw.send(&[&b"[".repeat(100_000)[..], b"\n"].concat()).unwrap();
    assert!(raw.receive().is_none_or(|answer| answer["error"].is_object()));

    // Half a request and gone.
    daemon.raw().send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"meth").unwrap();
    daemon.assert_alive();
}

#[test]
fn endless_lines_do_not_fill_the_memory() {
    let home = Home::new();
    let mut daemon = home.start();
    let mut raw = daemon.raw();
    let piece = vec![b'x'; MB as usize];
    let mut accepted = 0;
    while accepted < 100 && raw.send(&piece).is_ok() {
        accepted += 1;
    }
    // Either it hangs up or it discards what it reads.
    assert!(daemon.memory_kb() < 60_000, "{} kB", daemon.memory_kb());
    drop(raw);
    daemon.assert_alive();

    let mut raw = daemon.raw();
    let url = format!("https://example.com/{}", "a".repeat(MAX_MESSAGE_BYTES));
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "download.add", "params": {"url": url}});
    let _ = raw.send(format!("{request}\n").as_bytes());
    assert!(raw.receive().is_none_or(|answer| answer["error"].is_object()));
    daemon.assert_alive();
    assert!(call::<List>(&mut daemon.client(), Empty {}).is_empty());
}

#[test]
fn requests_in_unusual_pieces() {
    let home = Home::new();
    let daemon = home.start();
    let mut raw = daemon.raw();
    let request = |id: u64| format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":\"engine.info\"}}\n");
    // Without `params`, several at once, and blank lines in between.
    raw.send(format!("{}\n{}\r\n{}", request(1), request(2), request(3)).as_bytes()).unwrap();
    for id in 1..=3 {
        let answer = raw.receive().unwrap();
        assert_eq!((&answer["id"], &answer["jsonrpc"]), (&json!(id), &json!("2.0")));
        assert_eq!(answer["result"]["pid"], json!(daemon.pid()));
    }
    for byte in request(4).as_bytes() {
        raw.send(&[*byte]).unwrap();
    }
    assert_eq!(raw.receive().unwrap()["id"], json!(4));
    raw.send(b"{\"jsonrpc\":\"2.0\",\"id\":\"text\",\"method\":\"engine.info\",\"params\":{}}\n").unwrap();
    assert_eq!(raw.receive().unwrap()["id"], json!("text"));
}

#[test]
fn a_client_that_never_reads_does_not_hold_up_the_others() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let mut daemon = home.start();
    let mut lazy = daemon.raw();
    lazy.send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"events.subscribe\"}\n").unwrap();

    let mut client = daemon.client();
    let started = Instant::now();
    // Far more than the socket buffers and any reasonable queue can hold. The others buffer
    // less, and syncing each change takes them longer: 8 ms on a Mac.
    let (changes, limit) = if cfg!(target_os = "linux") { (10_000, 20) } else { (600, 60) };
    for change in 1..=changes {
        let patch = SettingsPatch { speed_limit: Some(change * MB), ..Default::default() };
        call::<UpdateSettings>(&mut client, patch);
    }
    let file = server.file("/a.bin", 20 * MB);
    let id = add(&mut client, file.url());
    completed(&mut client, id);
    assert!(started.elapsed() < Duration::from_secs(limit), "{:?}", started.elapsed());
    assert!(daemon.memory_kb() < 100_000, "{} kB", daemon.memory_kb());
    daemon.assert_alive();

    // It wakes up: the missed events are replaced by a new snapshot.
    assert_eq!(lazy.receive().unwrap()["id"], json!(1));
    let mut snapshots = 0;
    loop {
        let message = lazy.receive().expect("the connection was closed");
        if message["method"] == NOTIFY_SNAPSHOT {
            snapshots += 1;
            let download = &message["params"]["downloads"][0];
            if snapshots > 1 && download["state"] == "completed" {
                assert_eq!(message["params"]["settings"]["speed_limit"], json!(changes * MB));
                break;
            }
        }
    }
}

#[test]
fn shutdown_saves_progress() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let content = content_for("/a.bin", 20 * MB);
    let file = server.mount("/a.bin", Resource::new(content).throttle(MB));
    let mut daemon = home.start();
    set_connections(&mut daemon.client(), 4);
    let id = add(&mut daemon.client(), file.url());
    for step in 1..=2 {
        let seen =
            wait(&mut daemon.client(), id, "progress", |info| info.downloaded > step * 5 * MB).downloaded;
        if step == 1 {
            call::<Shutdown>(&mut daemon.client(), Empty {});
        } else {
            daemon.terminate();
        }
        assert!(daemon.wait().success());
        assert!(is_gone(&home.paths().socket));
        daemon = home.start();
        assert!(call::<Get>(&mut daemon.client(), Id { id }).downloaded >= seen);
    }
    file.update(|resource| resource.throttle = FAST);
    content.assert_file(&completed(&mut daemon.client(), id).path());
    assert!(file.sent() < content.size + 3 * MB, "sent {}", file.sent());
}

#[test]
fn downloads_go_on_without_clients() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let content = content_for("/a.bin", 6 * MB);
    let file = server.mount("/a.bin", Resource::new(content).throttle(MB));
    // Shorter than the download.
    let daemon = home.start_with(&["--idle-exit", "1"]);
    let mut client = daemon.client();
    set_connections(&mut client, 2);
    add(&mut client, file.url());
    drop(client);
    assert!(daemon.wait().success());
    content.assert_file(&home.downloads().join("a.bin"));
    assert!(is_gone(&home.paths().socket));
}

#[test]
fn a_connected_client_keeps_an_idle_engine_running() {
    let home = Home::new();
    let mut daemon = home.start_with(&["--idle-exit", "1"]);
    let subscription = daemon.client().subscribe().unwrap();
    thread::sleep(Duration::from_millis(2500));
    daemon.assert_alive();
    drop(subscription);
    assert!(daemon.wait().success());
}

/// The browser has given up waiting and keeps its own download.
#[test]
fn a_verified_download_is_dropped_if_its_client_has_gone() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let resource = Resource::new(content_for("/a.bin", MB)).delay(Duration::from_millis(500));
    let file = server.mount("/a.bin", resource);
    let daemon = home.start();
    let mut raw = daemon.raw();
    let params = json!({"url": file.url(), "verify": true});
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "download.add", "params": params});
    raw.send(format!("{request}\n").as_bytes()).unwrap();
    eventually("the request", || file.active() == 1);
    drop(raw);
    thread::sleep(Duration::from_secs(1));
    assert!(call::<List>(&mut daemon.client(), Empty {}).is_empty());
    assert!(!home.downloads().exists() || files_in(&home.downloads()).is_empty());
}

/// The browser may give up while its click renews a download that was there before.
#[test]
fn a_renewed_download_stays_if_its_client_has_gone() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let content = content_for("/a.bin", 8 * MB);
    let file = server.mount("/a.bin", Resource::new(content).throttle(MB));
    let daemon = home.start();
    let mut client = daemon.client();
    let id = add(&mut client, file.url());
    wait(&mut client, id, "progress", |info| info.downloaded > MB);
    call::<Pause>(&mut client, Id { id });
    assert!(call::<AwaitLink>(&mut client, AwaitLinkParams { id, awaits: true }).awaits_link);

    let new = server.mount("/new/a.bin", Resource::new(content).delay(Duration::from_millis(500)));
    let mut raw = daemon.raw();
    let params = json!({"url": new.url(), "verify": true, "expected_size": content.size});
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "download.add", "params": params});
    raw.send(format!("{request}\n").as_bytes()).unwrap();
    eventually("the request", || new.active() == 1);
    drop(raw);
    content.assert_file(&completed(&mut client, id).path());
    let all = call::<List>(&mut client, Empty {});
    assert_eq!((all.len(), all[0].url.as_str()), (1, new.url().as_str()));
}

#[test]
fn links_and_logins() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let daemon = home.start();
    let mut client = daemon.client();
    let file = server.file("/a.bin", KB);
    let id = add(&mut client, file.url());
    completed(&mut client, id);
    let mut raw = daemon.raw();
    let params = json!({"url": file.url(), "if_known": "refuse"});
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "download.add", "params": params});
    raw.send(format!("{request}\n").as_bytes()).unwrap();
    let error = &raw.receive().unwrap()["error"];
    assert_eq!((&error["code"], &error["data"]["id"]), (&json!(error_code::KNOWN), &json!(id)));

    let links = call::<ReadLinks>(&mut client, Text { text: "http://a.example/[1-3].zip".into() });
    assert_eq!(links.len(), 3);
    server.mount("/page", Resource::html("<title>T</title><a href='a.bin'>A</a>"));
    let page = call::<InspectPage>(&mut client, PageParams { url: server.url("/page"), cookies: Vec::new() });
    assert_eq!((page.title.as_str(), page.links[0].url.as_str()), ("T", file.url().as_str()));

    let host = format!("127.0.0.1:{}", server.port());
    let login = LoginParams { host: host.clone(), username: "me".into(), password: "topsecret".into() };
    let answer = serde_json::to_string(&call::<SetLogin>(&mut client, login)).unwrap();
    assert!(answer.contains(&host) && !answer.contains("topsecret"), "{answer}");
    assert!(call::<RemoveLogin>(&mut client, Host { host }).is_empty());

    let info =
        call::<Relocate>(&mut client, RelocateParams { id, filename: Some("b".into()), directory: None });
    assert_eq!((info.filename.as_str(), files_in(&home.downloads())), ("b.bin", vec!["b.bin".to_owned()]));
}

#[test]
fn many_clients_at_once() {
    let home = Home::new();
    let daemon = home.start();
    let mut idle: Vec<Client> = (0..100).map(|_| daemon.client()).collect();
    thread::scope(|scope| {
        for client in &mut idle {
            scope.spawn(|| {
                for _ in 0..20 {
                    assert_eq!(call::<Info>(client, Empty {}).pid, daemon.pid());
                }
            });
        }
    });
}

#[test]
fn a_shutdown_whose_client_has_gone_still_ends_the_process() {
    let home = Home::new();
    let daemon = home.start();
    let mut raw = daemon.raw();
    raw.send(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"engine.shutdown\"}\n").unwrap();
    // macOS cannot tell who has sent it any more once the client has gone, so the engine must have
    // let it in before.
    #[cfg(target_os = "macos")]
    thread::sleep(Duration::from_millis(100));
    drop(raw);
    assert!(daemon.wait().success());
    // Nothing is left that could remove the socket of the next engine.
    call::<List>(&mut home.start().client(), Empty {});
}

#[test]
fn subscribers_hear_about_a_deliberate_shutdown() {
    let home = Home::new();
    let daemon = home.start();
    let mut events = daemon.client().subscribe().unwrap();
    assert!(matches!(events.wait().unwrap(), Notification::Snapshot(_)));
    call::<Shutdown>(&mut daemon.client(), Empty {});
    assert_eq!(events.wait().unwrap(), Notification::Shutdown);
    assert!(matches!(events.wait(), Err(ldm_ipc::Error::Disconnected)));
    assert!(daemon.wait().success());
}

#[cfg(unix)]
#[test]
fn a_vanished_socket_comes_back() {
    let home = Home::new();
    let daemon = home.start_with(&["--idle-exit", "2"]);
    let _keeps_it_running = daemon.client();
    fs::remove_file(home.paths().socket).unwrap();
    eventually("the socket", || Client::connect(&home.paths().socket).is_ok());
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsStr;
    use std::io::{Read, Write};
    use std::process::Stdio;

    use ldm_ipc::{Paths, transport};
    use ldm_windows::process::spawn_detached;
    use windows_sys::Win32::System::Console::{AllocConsole, AttachConsole, FreeConsole};

    use super::*;

    /// Somebody else has the name, for example to get at the cookies.
    #[test]
    fn a_taken_name_is_reported() {
        // Lets several programs be the first.
        if ldm_windows::is_wine() {
            return;
        }
        let home = Home::new();
        let other = Home::new();
        let _daemon = other.start();
        let engine = home.command().env("LDM_SOCKET", other.paths().socket).stderr(Stdio::piped()).spawn();
        let output = engine.unwrap().wait_with_output().unwrap();
        assert!(!output.status.success());
        let message = String::from_utf8(output.stderr).unwrap();
        assert!(message.contains("another program uses the pipe"), "{message}");
    }

    #[test]
    fn an_isolated_state_needs_a_pipe_of_its_own() {
        let home = Home::new();
        let engine = home.command().env_remove("LDM_SOCKET").stderr(Stdio::piped()).spawn();
        let output = engine.unwrap().wait_with_output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("LDM_SOCKET"));
        assert_eq!(files_in(&home.paths().state_dir), ["settings.json"]);

        for socket in ["", r"C:\engine.sock", r"\\server\pipe\engine", r"\\.\pipe\"] {
            let error = transport::connect(socket.as_ref()).err().unwrap();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{socket}");
            let paths = Paths { socket: socket.into(), ..home.paths() };
            assert!(Client::connect_or_start(&paths).is_err_and(|error| error.to_string().contains("LDM_")));
        }
    }

    /// A program in a pipeline waits until everybody has closed the other end.
    #[test]
    fn a_detached_engine_holds_nothing_of_its_caller() {
        let home = Home::new();
        let paths = home.paths();
        let variables = [
            ("LDM_STATE_DIR", paths.state_dir.as_os_str()),
            ("LDM_SOCKET", paths.socket.as_os_str()),
            ("LDM_TEST_SPAWNS", OsStr::new("1")),
        ];
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "windows::spawns_an_engine_if_asked_to", "--nocapture"])
            .envs(variables)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = String::new();
        child.stdout.take().unwrap().read_to_string(&mut output).unwrap();
        assert!(child.wait().unwrap().success(), "{output}");
        let mut client = Client::connect(&paths.socket).unwrap();
        call::<Shutdown>(&mut client, Empty {});
        assert_eq!(fs::read_to_string(paths.log_file()).unwrap(), "");
    }

    /// Firefox puts native hosts in a job and ends all of it when it is done with them.
    #[test]
    fn a_detached_engine_outlives_the_job_of_its_caller() {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };

        let home = Home::new();
        let paths = home.paths();
        // SAFETY: a new job with limits of the stated size.
        let job = unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            assert!(!job.is_null());
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let size = size_of_val(&limits) as u32;
            let limits = (&raw const limits).cast();
            assert_ne!(SetInformationJobObject(job, JobObjectExtendedLimitInformation, limits, size), 0);
            OwnedHandle::from_raw_handle(job)
        };
        // Waits for its input, and thus for the job.
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "windows::spawns_an_engine_if_asked_to"])
            .envs([("LDM_STATE_DIR", paths.state_dir.as_os_str()), ("LDM_SOCKET", paths.socket.as_os_str())])
            .env("LDM_TEST_SPAWNS", "wait")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // SAFETY: both handles are valid.
        assert_ne!(unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) }, 0);
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(b"\n").unwrap();
        eventually("the engine", || Client::connect(&paths.socket).is_ok());
        let pid = call::<Info>(&mut Client::connect(&paths.socket).unwrap(), Empty {}).pid;
        drop(job);
        // It still waits for input, so only the job can have ended it.
        eventually("the end of the caller", || child.try_wait().unwrap().is_some());
        drop(stdin);
        let mut client = Client::connect(&paths.socket).unwrap();
        assert_eq!(call::<Info>(&mut client, Empty {}).pid, pid);
        call::<Shutdown>(&mut client, Empty {});
    }

    #[test]
    fn spawns_an_engine_if_asked_to() {
        let Ok(how) = std::env::var("LDM_TEST_SPAWNS") else { return };
        let mut line = String::new();
        if how == "wait" {
            std::io::stdin().read_line(&mut line).unwrap();
        }
        // SAFETY: have no preconditions.
        unsafe {
            FreeConsole();
            assert_ne!(AllocConsole(), 0, "no console to share");
        }
        let engine = std::path::absolute(env!("CARGO_BIN_EXE_ldmd")).unwrap();
        let engine = spawn_detached(&engine, &["--detach"], &[]).unwrap();
        let socket = Paths::from_env().socket;
        eventually("the engine", || Client::connect(&socket).is_ok());
        // SAFETY: have no preconditions. Attaching works only if the engine has a console.
        let shares_console = unsafe { FreeConsole() != 0 && AttachConsole(engine.id()) != 0 };
        assert!(!shares_console, "Ctrl+C would also end the engine");
        if how == "wait" {
            std::io::stdin().read_line(&mut line).unwrap();
        }
    }
}
