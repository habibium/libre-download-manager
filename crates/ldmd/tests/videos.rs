//! With a script in the place of yt-dlp, so that nothing but the processes matters here.
#![cfg(all(unix, feature = "videos"))]

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use ldm_ipc::protocol::{Add, Empty, Get, GetMediaTools, Id, InspectMedia, Method, UpdateSettings};
use ldm_ipc::types::{DownloadState, MediaSettings, SettingsPatch};
use serde_json::{Value, json};
use support::{Daemon, Home, call, eventually};

/// Hangs with a child, and notes both of their numbers.
const SCRIPT: &str = r#"#!/bin/sh
case "$*" in *--version) echo 9999.01.01; exit;; esac
echo "$*" >> "$0.arguments"
sleep 600 &
echo "$$ $!" >> "$0.processes"
sleep 600
"#;

struct Fake {
    program: std::path::PathBuf,
    path: String,
}

fn fake(home: &Home) -> Fake {
    let folder = home.path().join("bin");
    fs::create_dir(&folder).unwrap();
    let program = folder.join("yt-dlp");
    fs::write(&program, SCRIPT).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    Fake { program, path: format!("{}:/usr/bin:/bin", folder.display()) }
}

impl Fake {
    fn text(&self, kind: &str) -> String {
        fs::read_to_string(format!("{}.{kind}", self.program.display())).unwrap_or_default()
    }

    fn processes(&self) -> Vec<i32> {
        self.text("processes").split_whitespace().map(|pid| pid.parse().unwrap()).collect()
    }

    fn is_running(&self) -> bool {
        let state = |pid: &i32| {
            let output =
                std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output();
            let state = String::from_utf8(output.unwrap().stdout).unwrap();
            // Somebody else has to clear zombies away.
            !state.trim().is_empty() && !state.trim().starts_with('Z')
        };
        self.processes().iter().any(state)
    }
}

/// As a client writes it that leaves out what it does not know.
fn add(daemon: &Daemon, params: Value) -> u64 {
    let mut raw = daemon.raw();
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": Add::NAME, "params": params });
    raw.send(format!("{request}\n").as_bytes()).unwrap();
    raw.receive().unwrap()["result"]["id"].as_u64().unwrap()
}

#[test]
fn nothing_outlives_the_engine() {
    for how in ["killed", "terminated"] {
        let home = Home::new();
        let fake = fake(&home);
        let daemon = home.start_with_env(&[], &[("PATH", &fake.path)]);
        let mut client = daemon.client();
        assert!(call::<GetMediaTools>(&mut client, Empty {}).is_ready);
        let id = add(&daemon, json!({ "url": "https://fake.example/watch?token=secret", "media": {} }));
        eventually("both processes", || fake.processes().len() == 2);
        assert!(fake.is_running());
        assert_eq!(call::<Get>(&mut client, Id { id }).state, DownloadState::Connecting);
        assert!(!fake.text("arguments").contains("secret"));
        match how {
            "killed" => daemon.kill(),
            _ => {
                daemon.terminate();
                daemon.wait();
            }
        }
        eventually("the end of both", || !fake.is_running());
    }
}

#[test]
fn a_client_that_leaves_ends_its_search() {
    let home = Home::new();
    let fake = fake(&home);
    let daemon = home.start_with_env(&[], &[("PATH", &fake.path)]);
    let mut raw = daemon.raw();
    let params = json!({ "url": "https://fake.example/" });
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": InspectMedia::NAME, "params": params });
    raw.send(format!("{request}\n").as_bytes()).unwrap();
    eventually("both processes", || fake.processes().len() == 2);
    drop(raw);
    eventually("the end of both", || !fake.is_running());
}

#[test]
fn the_settings_fill_the_gaps() {
    let home = Home::new();
    let fake = fake(&home);
    let daemon = home.start_with_env(&[], &[("PATH", &fake.path)]);
    let mut client = daemon.client();
    let media = MediaSettings { max_height: Some(720), ..MediaSettings::default() };
    call::<UpdateSettings>(&mut client, SettingsPatch { media: Some(media), ..SettingsPatch::default() });
    for (index, (media, expected)) in
        [(json!({}), true), (json!({ "max_height": null }), false)].into_iter().enumerate()
    {
        let url = format!("https://fake.example/{index}");
        add(&daemon, json!({ "url": url, "media": media }));
        eventually("the call", || fake.text("arguments").lines().count() == index + 1);
        let arguments = fake.text("arguments");
        assert_eq!(arguments.lines().last().unwrap().contains("res:720"), expected, "{arguments}");
    }
}
