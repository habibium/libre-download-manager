#![allow(dead_code)] // Every test binary uses another part.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::num::NonZeroU16;
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use ldm_ipc::protocol::{Empty, Info, Method, PROTOCOL_VERSION, Shutdown};
use ldm_ipc::{Client, Paths};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Termios, Winsize, tcgetattr, tcsetwinsize};
use serde_json::{Value, json};
use tempfile::TempDir;

pub const LDM: &str = env!("CARGO_BIN_EXE_ldm");
const PATIENCE: Duration = Duration::from_secs(30);

/// The engine, built if somebody tests this package alone.
fn ldmd() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut build = Command::new(cargo);
        build.args(["build", "--quiet", "--package", "ldmd", "--message-format", "json"]);
        build.current_dir(env!("CARGO_MANIFEST_DIR")).stderr(Stdio::inherit());
        let output = build.output().unwrap();
        assert!(output.status.success(), "cannot build the engine");
        let messages = String::from_utf8(output.stdout).unwrap();
        let mut executables = messages.lines().filter_map(|line| {
            let message: Value = serde_json::from_str(line).ok()?;
            let is_engine = message["target"]["name"] == "ldmd";
            message["executable"].as_str().filter(|_| is_engine).map(PathBuf::from)
        });
        executables.next_back().expect("cargo names the engine it has built")
    })
}

/// Everything a program may touch: no test reaches the user's own files or engine.
pub struct Home(TempDir);

impl Home {
    pub fn new() -> Self {
        // Not below a long `TMPDIR`: the address of a socket has at most 107 bytes.
        let home = Self(tempfile::Builder::new().prefix("ldm").tempdir().unwrap());
        assert!(home.paths().socket.as_os_str().len() < 100, "the path for temporary files is too long");
        home
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn paths(&self) -> Paths {
        Paths { socket: self.path().join("run/s"), state_dir: self.path().join("state") }
    }

    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let paths = self.paths();
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("HOME", self.path())
            .env("LANG", "C.UTF-8")
            .env("TERM", "xterm-256color")
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("LDM_SOCKET", paths.socket)
            .env("LDM_STATE_DIR", paths.state_dir)
            .current_dir(self.path());
        command
    }

    pub fn ldm(&self, arguments: &[&str]) -> Command {
        let mut command = self.command(LDM);
        command.args(arguments).env("LDM_DAEMON", ldmd()).stdin(Stdio::null());
        command
    }

    /// Runs a command, and fails if that fails.
    #[track_caller]
    pub fn run(&self, arguments: &[&str]) -> String {
        let output = self.ldm(arguments).output().unwrap();
        assert!(output.status.success(), "{arguments:?}: {}", text(&output.stderr));
        text(&output.stdout)
    }

    pub fn client(&self) -> Client {
        Client::connect(&self.paths().socket).unwrap()
    }

    pub fn engine_pid(&self) -> u32 {
        self.client().call::<Info>(Empty {}).unwrap().pid
    }

    pub fn screen(&self, arguments: &[&str]) -> Pty {
        Pty::start(self.ldm(arguments), 80, 24)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Ok(mut client) = Client::connect(&self.paths().socket) {
            let _ = client.call::<Shutdown>(Empty {});
        }
    }
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// Status, standard output and standard error.
pub fn outcome(output: &Output) -> (Option<i32>, String, String) {
    (output.status.code(), text(&output.stdout), text(&output.stderr))
}

#[track_caller]
pub fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < PATIENCE, "waited in vain for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// A program in a terminal of its own.
pub struct Pty {
    pub child: Child,
    /// `None` after [`Pty::hang_up`].
    main: Option<File>,
    /// Keeps the terminal alive to see in which state it was left.
    other: Option<OwnedFd>,
    before: Termios,
    terminal: Arc<Mutex<vt100::Parser>>,
    received: Arc<Mutex<Vec<u8>>>,
    reader: Option<thread::JoinHandle<()>>,
    is_over: Arc<AtomicBool>,
}

impl Pty {
    pub fn start(command: Command, columns: u16, rows: u16) -> Self {
        Self::start_with(command, columns, rows, true)
    }

    /// Without `controls`, nobody tells the program when its terminal goes away.
    pub fn start_with(mut command: Command, columns: u16, rows: u16, controls: bool) -> Self {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY;
        #[cfg(target_os = "linux")]
        let flags = flags | OpenptFlags::CLOEXEC;
        let main = openpt(flags).unwrap();
        // The Mac cannot do this while opening.
        fcntl_setfd(&main, FdFlags::CLOEXEC).unwrap();
        grantpt(&main).unwrap();
        unlockpt(&main).unwrap();
        let name = ptsname(&main, Vec::new()).unwrap();
        let open = || {
            use std::os::unix::fs::OpenOptionsExt;
            let mut options = File::options();
            options.read(true).write(true).custom_flags(rustix::fs::OFlags::NOCTTY.bits() as i32);
            options.open(name.to_str().unwrap()).unwrap()
        };
        let other: OwnedFd = open().into();
        tcsetwinsize(&main, size(columns, rows)).unwrap();
        let before = tcgetattr(&other).unwrap();

        command.stdin(open()).stdout(open()).stderr(open());
        // SAFETY: only makes system calls that are allowed after a fork.
        unsafe {
            command.pre_exec(move || {
                rustix::process::setsid()?;
                if controls {
                    rustix::process::ioctl_tiocsctty(rustix::stdio::stdin())?;
                }
                Ok(())
            });
        }
        let child = command.spawn().unwrap();
        drop(command);

        let terminal = Arc::new(Mutex::new(vt100::Parser::new(cells(rows), cells(columns), 0)));
        let received = Arc::new(Mutex::new(Vec::new()));
        let main = File::from(main);
        let mut reader = main.try_clone().unwrap();
        let is_over = Arc::new(AtomicBool::new(false));
        let thread = thread::spawn({
            let (terminal, received, is_over) = (terminal.clone(), received.clone(), is_over.clone());
            move || {
                let mut buffer = [0; 65536];
                while !is_over.load(Ordering::Relaxed) {
                    let mut wait = [PollFd::new(&reader, PollFlags::IN)];
                    if poll(&mut wait, Some(&Timespec { tv_sec: 0, tv_nsec: 20_000_000 })) != Ok(1) {
                        continue;
                    }
                    let Ok(count @ 1..) = reader.read(&mut buffer) else { return };
                    received.lock().unwrap().extend_from_slice(&buffer[..count]);
                    terminal.lock().unwrap().process(&buffer[..count]);
                }
            }
        });
        Self {
            child,
            main: Some(main),
            other: Some(other),
            before,
            terminal,
            received,
            reader: Some(thread),
            is_over,
        }
    }

    pub fn send(&mut self, keys: impl AsRef<[u8]>) {
        self.main.as_mut().unwrap().write_all(keys.as_ref()).unwrap();
    }

    pub fn resize(&mut self, columns: u16, rows: u16) {
        self.terminal.lock().unwrap().screen_mut().set_size(cells(rows), cells(columns));
        tcsetwinsize(self.main.as_ref().unwrap(), size(columns, rows)).unwrap();
    }

    pub fn text(&self) -> String {
        self.terminal.lock().unwrap().screen().contents()
    }

    /// The first line with `part`.
    pub fn line(&self, part: &str) -> Option<String> {
        self.text().lines().find(|line| line.contains(part)).map(str::to_owned)
    }

    /// All that the program has written so far.
    pub fn sent(&self) -> String {
        String::from_utf8_lossy(&self.received.lock().unwrap()).into_owned()
    }

    pub fn received(&self) -> usize {
        self.received.lock().unwrap().len()
    }

    #[track_caller]
    pub fn wait_for(&self, part: &str) {
        self.wait_until(part, |text| text.contains(part));
    }

    #[track_caller]
    pub fn wait_until(&self, what: &str, condition: impl Fn(&str) -> bool) {
        let start = Instant::now();
        loop {
            let text = self.text();
            if condition(&text) {
                return;
            }
            assert!(start.elapsed() < PATIENCE, "waited in vain for {what:?}:\n{text}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[track_caller]
    pub fn wait_for_exit(&mut self) -> ExitStatus {
        let start = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(start.elapsed() < PATIENCE, "the program does not end:\n{}", self.text());
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// As with Ctrl+S, or a connection that hangs.
    pub fn stop_reading(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        self.reader.take().unwrap().join().unwrap();
    }

    /// The terminal goes away, as when its window is closed.
    pub fn hang_up(&mut self) {
        if self.reader.is_some() {
            self.stop_reading();
        }
        (self.main, self.other) = (None, None);
    }

    /// It shows again what is typed, for example.
    #[track_caller]
    pub fn assert_modes(&self) {
        // The Mac takes the other end away from everybody once the program that controls it has ended.
        let after = tcgetattr(self.main.as_ref().unwrap()).unwrap();
        assert_eq!(after.local_modes, self.before.local_modes);
        assert_eq!(after.input_modes, self.before.input_modes);
        assert_eq!(after.output_modes, self.before.output_modes);
    }

    /// Everything that the program has changed about the terminal is as before.
    #[track_caller]
    pub fn assert_restored(&self) {
        let expected = (false, false, false, vt100::MouseProtocolMode::None);
        let state = || {
            let terminal = self.terminal.lock().unwrap();
            let screen = terminal.screen();
            (
                screen.alternate_screen(),
                screen.hide_cursor(),
                screen.bracketed_paste(),
                screen.mouse_protocol_mode(),
            )
        };
        eventually("the terminal to be restored", || state() == expected);
        self.assert_modes();
        let received = self.received.lock().unwrap();
        let last = |code: &str| received.windows(code.len()).rposition(|window| window == code.as_bytes());
        assert!(last("\x1b[?7h") > last("\x1b[?7l"), "lines do not wrap any more");
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        // On the Mac, not even a killed program ends before somebody has read what it wrote.
        self.hang_up();
        let _ = self.child.wait();
    }
}

fn cells(count: u16) -> NonZeroU16 {
    NonZeroU16::new(count).unwrap()
}

fn size(columns: u16, rows: u16) -> Winsize {
    Winsize { ws_col: columns, ws_row: rows, ws_xpixel: 0, ws_ypixel: 0 }
}

type Answer = Result<Value, (i64, String)>;

/// Speaks the protocol of the engine, with answers made up by the test.
pub struct FakeEngine {
    calls: Arc<Mutex<Vec<(String, Value)>>>,
}

impl FakeEngine {
    pub fn start(
        home: &Home,
        answer: impl Fn(&str, &Value) -> Option<Answer> + Send + Sync + 'static,
    ) -> Self {
        let socket = home.paths().socket;
        std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
        let listener = UnixListener::bind(socket).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let answer = Arc::new(answer);
        thread::spawn({
            let calls = calls.clone();
            move || {
                for stream in listener.incoming() {
                    let (calls, answer) = (calls.clone(), answer.clone());
                    thread::spawn(move || serve(stream.unwrap(), &calls, &*answer));
                }
            }
        });
        Self { calls }
    }

    /// Parameters of the last call of this method.
    pub fn last(&self, method: &str) -> Option<Value> {
        let calls = self.calls.lock().unwrap();
        calls.iter().rfind(|(name, _)| name == method).map(|(_, params)| params.clone())
    }
}

fn serve(
    stream: UnixStream,
    calls: &Mutex<Vec<(String, Value)>>,
    answer: &dyn Fn(&str, &Value) -> Option<Answer>,
) {
    let mut writer = stream.try_clone().unwrap();
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let request: Value = serde_json::from_str(&line).unwrap();
        let (method, params) = (request["method"].as_str().unwrap(), &request["params"]);
        calls.lock().unwrap().push((method.to_owned(), params.clone()));
        let result = answer(method, params).unwrap_or_else(|| match method {
            Info::NAME => Ok(json!({ "version": "9.9", "protocol": PROTOCOL_VERSION, "pid": 1 })),
            "events.subscribe" => Ok(json!({})),
            "settings.get" => Ok(json!(ldm_ipc::types::Settings::default())),
            method => {
                Err((ldm_ipc::protocol::error_code::METHOD_NOT_FOUND, format!("unknown method {method}")))
            }
        });
        let mut response = json!({ "jsonrpc": "2.0", "id": request["id"] });
        match result {
            Ok(result) => response["result"] = result,
            Err((code, message)) => response["error"] = json!({ "code": code, "message": message }),
        }
        let _ = writeln!(writer, "{response}");
        if method == "events.subscribe" {
            let snapshot = json!({ "downloads": [], "settings": ldm_ipc::types::Settings::default() });
            let _ =
                writeln!(writer, "{}", json!({ "jsonrpc": "2.0", "method": "snapshot", "params": snapshot }));
        }
    }
}
