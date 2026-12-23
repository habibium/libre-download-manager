#![allow(dead_code)] // Every test binary uses another part.

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use ldm_ipc::protocol::{Add, Get, Id, Info, Method, UpdateSettings};
use ldm_ipc::types::{AddRequest, DownloadId, DownloadInfo, DownloadState, SettingsPatch};
use ldm_ipc::{Client, Paths, transport};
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
        let home = Self(tempfile::tempdir().unwrap());
        // Windows does not ask the environment where the downloads folder is.
        #[cfg(windows)]
        {
            let settings = serde_json::json!({"download_dir": home.downloads()});
            fs::create_dir(home.path().join("state")).unwrap();
            fs::write(home.path().join("state/settings.json"), settings.to_string()).unwrap();
        }
        home
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn paths(&self) -> Paths {
        Paths { socket: self.address("engine"), state_dir: self.path().join("state") }
    }

    pub fn address(&self, name: &str) -> PathBuf {
        if cfg!(windows) {
            let unique = self.path().file_name().unwrap().to_str().unwrap();
            format!(r"\\.\pipe\ldm-test{unique}-{name}").into()
        } else {
            self.path().join(format!("run/{name}.sock"))
        }
    }

    pub fn downloads(&self) -> PathBuf {
        self.path().join("Downloads")
    }

    pub fn command(&self) -> Command {
        let paths = self.paths();
        let mut command = Command::new(env!("CARGO_BIN_EXE_ldmd"));
        // Windows programs do not even get a network connection without `SystemRoot`.
        if cfg!(unix) {
            command.env_clear();
        }
        command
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
        self.start_with_env(arguments, &[])
    }

    pub fn start_with_env(&self, arguments: &[&str], environment: &[(&str, &str)]) -> Daemon {
        let mut command = self.command();
        command.args(arguments).envs(environment.iter().copied());
        let mut daemon = Daemon { child: command.spawn().unwrap(), paths: self.paths() };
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
        let stream = transport::connect(&self.paths.socket).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        #[cfg(unix)]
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

    /// As the system does it at the end of a session.
    pub fn terminate(&self) {
        platform::terminate(self.pid());
    }

    pub fn wait(mut self) -> ExitStatus {
        wait_for_exit(&mut self.child)
    }

    pub fn memory_kb(&self) -> u64 {
        platform::memory_kb(self.pid())
    }
}

/// Without connecting, which would keep an engine on Windows from going away.
pub fn is_gone(socket: &Path) -> bool {
    match cfg!(windows) {
        true => transport::connect(socket).is_err_and(|error| error.kind() == ErrorKind::NotFound),
        false => !socket.exists(),
    }
}

#[cfg(unix)]
mod platform {
    use std::process::Command;

    use rustix::process::{Pid, Signal, kill_process};

    pub fn terminate(pid: u32) {
        kill_process(Pid::from_raw(pid as i32).unwrap(), Signal::TERM).unwrap();
    }

    pub fn memory_kb(pid: u32) -> u64 {
        let output = Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output();
        String::from_utf8(output.unwrap().stdout).unwrap().trim().parse().unwrap()
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr;

    use ldm_windows::text::wide;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_ENDSESSION,
    };

    pub fn terminate(pid: u32) {
        let class = wide("io.github.habibium.LibreDownloadManager.Engine");
        let mut window = ptr::null_mut();
        super::eventually("the engine's window", || {
            // SAFETY: the class name ends with a zero.
            unsafe {
                window = FindWindowExW(ptr::null_mut(), window, class.as_ptr(), ptr::null());
                let mut owner = 0;
                !window.is_null() && GetWindowThreadProcessId(window, &mut owner) != 0 && owner == pid
            }
        });
        // SAFETY: has no preconditions.
        assert_ne!(unsafe { PostMessageW(window, WM_ENDSESSION, 1, 0) }, 0);
    }

    pub fn memory_kb(pid: u32) -> u64 {
        // SAFETY: the structure is as large as stated.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            assert!(!process.is_null());
            let process = OwnedHandle::from_raw_handle(process);
            let mut counters = PROCESS_MEMORY_COUNTERS::default();
            let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            assert_ne!(K32GetProcessMemoryInfo(process.as_raw_handle(), &mut counters, size), 0);
            counters.WorkingSetSize as u64 / 1024
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Speaks to the socket without the client library.
pub struct Raw(BufReader<transport::Stream>);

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
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                panic!("no answer")
            }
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
