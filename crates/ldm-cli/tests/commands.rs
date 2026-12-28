//! The plain commands, as a script or a shell runs them.
#![cfg(unix)]

mod support;

use std::fs;
use std::io::Write;
use std::process::Stdio;

use ldm_testserver::{Resource, TestServer, content_for};
use serde_json::{Value, json};
use support::*;

const NOT_FOUND: i64 = ldm_ipc::protocol::error_code::NOT_FOUND;

#[test]
fn lists_priorities_details_and_statistics() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let slow =
        server.mount("/slow.bin", Resource::new(content_for("/slow.bin", 50_000_000)).throttle(100_000));
    let quick = server.file("/quick.bin", 70_000);

    let mut add = home.ldm(&["add", "--from-file", "-", "--priority", "low", "--json"]);
    let mut child = add.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let list = format!("# two files\n{}\n\n{}\n", slow.url(), quick.url());
    child.stdin.take().unwrap().write_all(list.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let added: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!((added[0]["id"].as_u64(), added[1]["priority"].as_str()), (Some(1), Some("low")));
    home.run(&["follow", "2"]);

    assert_eq!(home.run(&["priority", "1", "high"]), "High priority for 1: slow.bin\n");
    let list = home.run(&["list"]);
    assert!(list.starts_with("ID  DONE  NAME") && list.contains("High priority"), "{list}");
    assert!(!list.contains('\x1b'));

    let mut info = String::new();
    eventually("a speed", || {
        info = home.run(&["info", "1"]);
        info.contains("Speed")
    });
    for part in ["slow.bin", "Speed", "Parts", "Sources", "Priority     High", "Can resume   Yes"] {
        assert!(info.contains(part), "no {part} in\n{info}");
    }
    assert!(!info.contains('\x1b') && info.lines().all(|line| line.chars().count() <= 80), "{info}");
    let info: Value = serde_json::from_str(&home.run(&["info", "1", "--json"])).unwrap();
    assert_eq!(info["details"]["map"].as_array().unwrap().len(), 256);
    assert_eq!(info["download"]["priority"], "high");

    let stats = home.run(&["stats"]);
    assert!(
        stats.contains("Today") && stats.contains("Last 7 days") && stats.contains("Free space"),
        "{stats}"
    );
    let stats: Value = serde_json::from_str(&home.run(&["stats", "--json"])).unwrap();
    assert_eq!(stats["total_files"], 1);
    assert_eq!(home.run(&["complete", "ids"]), "1\tslow.bin\n2\tquick.bin\n");
}

#[test]
fn mistakes_come_with_the_next_step() {
    let home = Home::new();
    for command in [
        &["info", "7"][..],
        &["limit", "7", "1M"],
        &["pause", "7"],
        &["priority", "7", "low"],
        &["files", "7"],
    ] {
        let (code, _, error) = outcome(&home.ldm(command).output().unwrap());
        assert_eq!((code, error.as_str()), (Some(1), "ldm: no download 7; 'ldm list' shows them\n"));
    }
    let (code, _, error) = outcome(&home.ldm(&["prio", "7"]).output().unwrap());
    assert_eq!((code, error.as_str()), (Some(2), "ldm: unknown command 'prio'. 'ldm --help' lists them\n"));
    let (code, _, error) = outcome(&home.ldm(&["add", "missing.torrent"]).output().unwrap());
    assert_eq!(code, Some(1));
    assert!(error.contains("there is no file missing.torrent"), "{error}");
}

#[test]
fn settings_of_the_new_functions() {
    let home = Home::new();
    let all = home.run(&["settings"]);
    let value = |key: &str| {
        let line = all.lines().find(|line| line.trim_start().starts_with(key));
        line.and_then(|line| line.split_whitespace().nth(1)).map(str::to_owned)
    };
    assert_eq!((value("mirrors "), value("seed-ratio ")), (Some("on".into()), Some("100%".into())));
    assert!(all.starts_with("General\n") && all.contains("\nSpeed and times\n"), "{all}");
    for (key, value, shown) in [
        ("mirrors", "off", "off"),
        ("github-proxies", "https://a.example,https://b.example", "https://a.example,https://b.example"),
        ("github-proxies", "none", "none"),
        ("upload-limit", "2M", "2.0 MB/s"),
        ("seed-ratio", "150", "150%"),
        ("torrent-port", "51413", "51413"),
        ("torrent-port", "any", "any"),
        ("torrent-upnp", "on", "on"),
        ("download-hours", "Mon-Fri 1:00-7:00", "mon-fri 01:00-07:00"),
        ("download-hours", "off", "off"),
        ("slow-limit", "500k", "500.0 kB/s"),
        ("video-quality", "1080p", "1080"),
        ("video-format", "compatible", "compatible"),
        ("video-subtitles", "en,bn", "en,bn"),
        ("run-after", "scan 'my file' {file}", "scan \"my file\" {file}"),
        ("no-proxy", "local,example.org", "local,example.org"),
        ("no-proxy", "default", "local"),
        ("tracker-lists", "none", "none"),
    ] {
        home.run(&["settings", key, value]);
        assert_eq!(home.run(&["settings", key]), format!("{shown}\n"));
    }
    let settings: Value = serde_json::from_str(&home.run(&["settings", "--json"])).unwrap();
    assert_eq!(
        (settings["seed_ratio"].as_u64(), settings["use_mirrors"].as_bool()),
        (Some(150), Some(false))
    );
}

#[test]
fn colours_only_where_somebody_sees_them() {
    let home = Home::new();
    home.run(&["list"]);
    let run = |variables: &[(&str, &str)]| {
        let mut command = home.ldm(&["stats"]);
        command.envs(variables.iter().copied());
        let mut screen = Pty::start(command, 100, 40);
        assert!(screen.wait_for_exit().success());
        screen.wait_for("Free space");
        screen.sent()
    };
    assert!(run(&[]).contains("\x1b[1mDownloaded\x1b[0m"));
    let is_coloured = |text: &str| (31..=36).any(|color| text.contains(&format!("\x1b[{color}m")));
    assert!(!is_coloured(&run(&[("NO_COLOR", "1")])));
    assert!(!run(&[("TERM", "dumb")]).contains('\x1b'));
    let plain = run(&[("LANG", "C")]);
    assert!(plain.replace('\x1b', "").is_ascii(), "{plain}");
}

#[test]
fn bash_completes_commands_ids_and_files() {
    let home = Home::new();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/completions/ldm.bash");
    fs::write(home.path().join("my file.torrent"), "").unwrap();
    fs::write(home.path().join("other.txt"), "").unwrap();
    let complete = |words: &str| {
        let body = format!(
            "ldm() {{ '{LDM}' \"$@\"; }}; . '{script}'; COMP_WORDS=({words}); COMP_CWORD=$((${{#COMP_WORDS[@]}} - 1)); \
             _ldm; printf '%s|' \"${{COMPREPLY[@]}}\""
        );
        let output = home.command("bash").args(["--norc", "-c", &body]).output().unwrap();
        assert!(output.stderr.is_empty(), "{}", text(&output.stderr));
        text(&output.stdout)
    };
    assert_eq!(complete("ldm pri"), "priority|");
    assert_eq!(complete("ldm add --pr"), "--priority|");
    assert_eq!(complete("ldm add ''"), "my file.torrent|");
    assert_eq!(complete("ldm settings mirrors ''"), "on|off|");
    assert_eq!(complete("ldm video-tools i"), "install|");
    assert_eq!(complete("ldm links https://e.example --ty"), "--type|");
    assert_eq!(complete("ldm pause ''"), "all|");
    let server = TestServer::start_blocking();
    home.run(&["add", &server.file("/a.bin", 10).url(), "--paused"]);
    assert_eq!(complete("ldm pause ''"), "1|all|");
    assert_eq!(complete("ldm queue 1 u"), "up|");
    assert_eq!(complete("ldm category do"), "document|");

    // Names from strangers are neither run nor taken for patterns.
    for name in ["a.torrent", "b.torrent", "[ab].torrent", "$(proof).torrent"] {
        fs::write(home.path().join(name), "").unwrap();
    }
    assert_eq!(complete("ldm add '[a'"), "[ab].torrent|");
    assert_eq!(complete("ldm add '$'"), "$(proof).torrent|");
    fs::write(home.path().join("password"), "secret").unwrap();
    home.run(&["login", "http://$(proof).example/", "--user", "ada", "--password-file", "password"]);
    assert_eq!(complete("ldm login ''"), "\\$\\(proof\\).example|--json|");
    assert_eq!(complete("ldm login '$'"), "\\$\\(proof\\).example|");
    assert_eq!(complete("ldm login '\\$\\('"), "\\$\\(proof\\).example|");
}

#[test]
fn completing_does_not_start_an_engine() {
    let home = Home::new();
    assert_eq!(home.run(&["complete", "ids"]), "");
    assert!(!home.paths().socket.exists());
}

// Torrents, which need an engine that knows them.

fn preview() -> Value {
    let file = |index: u32, path: &str, size: u64| json!({ "index": index, "path": path, "size": size, "downloaded": 0, "selected": true });
    json!({
        "name": "Alpine 3.23",
        "info_hash": "c12fe1c06bba254a9dc9f519b335aa7c1367a88a",
        "total": 300,
        "files": [file(0, "a.iso", 100), file(1, "b.iso", 100), file(2, "docs/c\u{1b}[31m.txt", 100)],
    })
}

fn torrent_download() -> Value {
    json!({
        "id": 3, "url": "", "filename": "Alpine 3.23", "directory": "/tmp", "state": "queued", "total": 300,
        "downloaded": 0, "speed": 0, "eta_seconds": null, "connections": 0, "resumable": null, "speed_limit": 0,
        "error": null, "created_at": 1, "finished_at": null, "kind": "torrent",
        "text": { "status": "Queued", "size": "", "speed": "", "eta": "", "summary": "Queued" },
    })
}

fn with_torrents(home: &Home) -> FakeEngine {
    FakeEngine::start(home, |method, params| {
        Some(match method {
            "torrent.inspect" => Ok(preview()),
            "download.add" | "download.select_files" => Ok(torrent_download()),
            "download.get" if params["id"] == 3 => Ok(torrent_download()),
            "download.details" if params["id"] == 3 => {
                let files = preview()["files"].clone();
                Ok(json!({ "id": 3, "torrent": { "info_hash": "c12f", "files": files, "known_peers": 12 } }))
            }
            "download.get" | "download.details" => Err((NOT_FOUND, "there is no download".into())),
            _ => return None,
        })
    })
}

#[test]
fn torrents_are_added_with_a_choice_of_files() {
    let home = Home::new();
    let engine = with_torrents(&home);
    fs::write(home.path().join("alpine.torrent"), "d4:infod4:name6:alpineee").unwrap();
    let added = home.run(&["add", "alpine.torrent", "--files", "1,3", "--priority", "high"]);
    assert_eq!(added, "Added 3: /tmp/Alpine 3.23\n");
    let request = engine.last("download.add").unwrap();
    assert_eq!(request["torrent"], "ZDQ6aW5mb2Q0Om5hbWU2OmFscGluZWVl");
    assert_eq!(
        (&request["files"], &request["priority"], &request["url"]),
        (&json!([0, 2]), &json!("high"), &json!(""))
    );

    let hash = "ab".repeat(32);
    home.run(&["add", "magnet:?xt=urn:btih:c12f", "--checksum", &hash, "--mirror", "https://m.example/a"]);
    let request = engine.last("download.add").unwrap();
    assert_eq!(request["url"], "magnet:?xt=urn:btih:c12f");
    assert_eq!(request["checksum"], format!("sha256:{hash}"));
    assert_eq!(request["mirrors"], json!(["https://m.example/a"]));
}

#[test]
fn files_of_a_torrent_are_listed_and_chosen() {
    let home = Home::new();
    let engine = with_torrents(&home);
    let new = home.run(&["files", "magnet:?xt=urn:btih:c12f"]);
    assert!(new.starts_with("Alpine 3.23  300 B\n 1  [x]      100 B  a.iso\n"), "{new}");
    assert!(!new.contains('\x1b'));

    let changed = home.run(&["files", "3", "--select", "2-3"]);
    assert_eq!(engine.last("download.select_files"), Some(json!({ "id": 3, "files": [1, 2] })));
    assert!(changed.starts_with(" 1  [ ]      100 B    0%  a.iso\n 2  [x]"), "{changed}");
    let (code, _, error) = outcome(&home.ldm(&["files", "3", "--select", "4"]).output().unwrap());
    assert_eq!((code, error.as_str()), (Some(1), "ldm: there is no file 4, only 3\n"));

    let info = home.run(&["info", "3"]);
    assert!(info.contains("Files        3 of 3 chosen") && info.contains("0 connected, 12 known"), "{info}");
    let files: Value = serde_json::from_str(&home.run(&["files", "3", "--json"])).unwrap();
    assert_eq!(files[0]["path"], "a.iso");
}

#[test]
fn an_engine_without_torrents_is_explained() {
    let home = Home::new();
    let _engine = FakeEngine::start(&home, |_, _| None);
    let (code, _, error) = outcome(&home.ldm(&["files", "magnet:?xt=urn:btih:c12f"]).output().unwrap());
    assert_eq!(code, Some(1));
    assert!(error.contains("cannot do this") && error.contains("'ldm stop'"), "{error}");
}

#[test]
fn the_screen_lets_choose_files_before_adding() {
    let home = Home::new();
    let engine = with_torrents(&home);
    let mut screen = home.screen(&["tui", "magnet:?xt=urn:btih:c12f"]);
    screen.wait_for("magnet:?xt=urn:btih:c12f");
    screen.send("\r");
    screen.wait_for("3 of 3 files, 300 B");
    screen.wait_for("docs/");
    screen.send("\x1b[B\x1b[B ");
    screen.wait_for("2 of 3 files, 200 B");
    screen.send("\r");
    screen.wait_for("Added Alpine 3.23");
    assert_eq!(engine.last("download.add").unwrap()["files"], json!([0, 1]));
}
