#![allow(dead_code)] // Every test binary uses another part.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use ldm_ipc::protocol::{Add, Get, Id, Info, Method, UpdateSettings};
use ldm_ipc::types::{AddRequest, DownloadId, DownloadInfo, DownloadState, SettingsPatch};
use ldm_ipc::{Client, Paths};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::Value;
use tempfile::TempDir;

pub const KB: u64 = 1000;
pub const MB: u64 = 1000 * KB;
/// Quick, but unlike an unlimited server it does not fill the socket buffers with
/// megabytes that nobody asked for, which would hide what the engine wastes.
pub const FAST: u64 = 10 * MB;

const PATIENCE: Duration = Duration::from_secs(30);

/// Everything an engine may touch: no test reaches the user's own files.
pub struct Home(TempDir);

impl Home {
    pub fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn paths(&self) -> Paths {
        Paths { socket: self.path().join("run/engine.sock"), state_dir: self.path().join("state") }
    }

    pub fn downloads(&self) -> PathBuf {
        self.path().join("Downloads")
    }

    pub fn command(&self) -> Command {
        let paths = self.paths();
        let mut command = Command::new(env!("CARGO_BIN_EXE_ldmd"));
        command
            .env_clear()
            .env("HOME", self.path())
            .env("LDM_SOCKET", paths.socket)
            .env("LDM_STATE_DIR", paths.state_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        command
    }

    pub fn start(&self) -> Daemon {
        self.start_with(&[])
    }

    pub fn start_with(&self, arguments: &[&str]) -> Daemon {
        let mut daemon =
            Daemon { child: self.command().args(arguments).spawn().unwrap(), paths: self.paths() };
        eventually("the socket", || {
            assert_eq!(daemon.child.try_wait().unwrap(), None, "the engine did not start");
            Client::connect(&daemon.paths.socket).is_ok()
        });
        daemon
    }
}

pub struct Daemon {
    child: Child,
    paths: Paths,
}

impl Daemon {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn client(&self) -> Client {
        let client = Client::connect(&self.paths.socket).unwrap();
        client.set_timeout(Some(PATIENCE)).unwrap();
        client
    }

    pub fn raw(&self) -> Raw {
        let stream = UnixStream::connect(&self.paths.socket).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.set_write_timeout(Some(PATIENCE)).unwrap();
        Raw(BufReader::new(stream))
    }

    #[track_caller]
    pub fn assert_alive(&mut self) {
        assert_eq!(self.child.try_wait().unwrap(), None, "the engine is gone");
        assert_eq!(call::<Info>(&mut self.client(), Default::default()).pid, self.pid());
    }

    pub fn kill(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    pub fn terminate(&self) {
        kill_process(Pid::from_child(&self.child), Signal::TERM).unwrap();
    }

    pub fn wait(mut self) -> ExitStatus {
        wait_for_exit(&mut self.child)
    }

    pub fn memory_kb(&self) -> u64 {
        let status = fs::read_to_string(format!("/proc/{}/status", self.pid())).unwrap();
        let line = status.lines().find(|line| line.starts_with("VmRSS:")).unwrap();
        line.split_whitespace().nth(1).unwrap().parse().unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Speaks to the socket without the client library.
pub struct Raw(BufReader<UnixStream>);

impl Raw {
    pub fn send(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.0.get_mut().write_all(bytes)
    }

    /// `None` once the engine has closed the connection.
    pub fn receive(&mut self) -> Option<Value> {
        let mut line = String::new();
        match self.0.read_line(&mut line) {
            Ok(0) => None,
            Ok(_) => Some(serde_json::from_str(&line).unwrap()),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => panic!("no answer"),
            Err(_) => None,
        }
    }
}

pub fn wait_for_exit(child: &mut Child) -> ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if start.elapsed() > PATIENCE {
            let _ = child.kill();
            panic!("the engine does not exit");
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[track_caller]
pub fn call<M: Method>(client: &mut Client, params: M::Params) -> M::Output {
    client.call::<M>(params).unwrap_or_else(|error| panic!("{}: {error}", M::NAME))
}

#[track_caller]
pub fn error_code<M: Method>(client: &mut Client, params: M::Params) -> i64 {
    match client.call::<M>(params) {
        Err(ldm_ipc::client::Error::Rpc(error)) => {
            assert!(!error.message.is_empty());
            error.code
        }
        Err(error) => panic!("{}: {error}", M::NAME),
        Ok(_) => panic!("{} succeeded", M::NAME),
    }
}

pub fn add(client: &mut Client, url: String) -> DownloadId {
    call::<Add>(client, AddRequest::new(url)).id
}

pub fn set_connections(client: &mut Client, connections: u32) {
    call::<UpdateSettings>(client, SettingsPatch { connections: Some(connections), ..Default::default() });
}

pub fn wait(
    client: &mut Client,
    id: DownloadId,
    what: &str,
    condition: impl Fn(&DownloadInfo) -> bool,
) -> DownloadInfo {
    let start = Instant::now();
    loop {
        let info = call::<Get>(client, Id { id });
        if condition(&info) {
            return info;
        }
        assert!(start.elapsed() < PATIENCE, "waited in vain for {what}: {info:#?}");
        thread::sleep(Duration::from_millis(10));
    }
}

pub fn completed(client: &mut Client, id: DownloadId) -> DownloadInfo {
    let info = wait(client, id, "completion", |info| info.state.is_finished());
    assert_eq!(info.state, DownloadState::Completed, "{info:#?}");
    info
}

pub fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < PATIENCE, "waited in vain for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

pub fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> =
        fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}
