//! Blocking client. UIs run it on a background thread, the CLI uses it directly.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use std::{fmt, thread};

use ldm_types::{EngineEvent, Snapshot};
use serde::Deserialize;
use serde_json::Value;

use crate::paths::{self, Paths};
use crate::protocol::{
    Empty, Info, Method, NOTIFY_EVENT, NOTIFY_SHUTDOWN, NOTIFY_SNAPSHOT, Request, Response, RpcError,
    Subscribe,
};
use crate::transport::{self, Stream};

/// It is ended after that, so a slow disk needs enough of it.
const START_TIMEOUT: Duration = Duration::from_secs(10);
const START_POLL: Duration = Duration::from_millis(20);
const RESTART_PAUSE: Duration = Duration::from_millis(300);

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The engine closed the connection.
    Disconnected,
    Protocol(String),
    /// The engine refused the call; the message is fit for the user.
    Rpc(RpcError),
    CannotStart(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot talk to the download engine: {error}"),
            Self::Disconnected => f.write_str("the download engine closed the connection"),
            Self::Protocol(detail) => write!(f, "unexpected answer from the download engine: {detail}"),
            Self::Rpc(error) => f.write_str(&error.message),
            Self::CannotStart(detail) => write!(f, "cannot start the download engine: {detail}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub struct Client {
    stream: BufReader<Stream>,
    next_id: u64,
}

impl Client {
    pub fn connect(socket: &Path) -> io::Result<Self> {
        Ok(Self { stream: BufReader::new(transport::connect(socket)?), next_id: 1 })
    }

    /// Connects to the running engine, starting it first if necessary.
    pub fn connect_or_start(paths: &Paths) -> Result<Self, Error> {
        match Self::connect(&paths.socket) {
            Ok(client) => return Ok(client),
            // An address that cannot be used, which no engine can change.
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => return Err(error.into()),
            Err(_) => {}
        }
        let deadline = Instant::now() + START_TIMEOUT;
        let mut child = spawn_daemon(paths)?;
        loop {
            thread::sleep(START_POLL);
            if let Ok(mut client) = Self::connect(&paths.socket) {
                // Another client was faster. Our engine would wait for the lock
                // and take over as soon as the user stops the other one.
                if client.call::<Info>(Empty {}).is_ok_and(|info| info.pid != child.id()) {
                    child.kill()?;
                }
                // Reaps the engine should it exit before this process does.
                thread::spawn(move || child.wait());
                return Ok(client);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::CannotStart(start_failure(paths)));
            }
            // The previous engine may still be shutting down and hold the lock.
            if child.try_wait()?.is_some() {
                thread::sleep(RESTART_PAUSE);
                child = spawn_daemon(paths)?;
            }
        }
    }

    /// `None` waits forever, which is the default.
    pub fn set_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.stream.get_ref().set_read_timeout(timeout)
    }

    /// What ends a call from another thread. The call then fails with [`Error::Disconnected`], and the engine
    /// gives up what nobody waits for any more.
    #[cfg(unix)]
    pub fn closer(&self) -> io::Result<impl FnOnce() + Send + use<>> {
        let stream = self.stream.get_ref().try_clone()?;
        Ok(move || {
            // Fails only if it is closed already.
            let _ = stream.shutdown(std::net::Shutdown::Both);
        })
    }

    pub fn call<M: Method>(&mut self, params: M::Params) -> Result<M::Output, Error> {
        let id = Value::from(self.next_id);
        self.next_id += 1;
        let request = Request {
            jsonrpc: "2.0".into(),
            id: Some(id.clone()),
            method: M::NAME.into(),
            params: to_value(params)?,
        };
        let mut line = serde_json::to_vec(&request).map_err(protocol_error)?;
        line.push(b'\n');
        self.stream.get_mut().write_all(&line)?;

        let response: Response = read_message(&mut self.stream)?.ok_or(Error::Disconnected)?;
        if response.id != id {
            return Err(Error::Protocol("response does not match the request".into()));
        }
        match response.error {
            Some(error) => Err(Error::Rpc(error)),
            None => serde_json::from_value(response.result.unwrap_or_default()).map_err(protocol_error),
        }
    }

    /// Turns this connection into an event stream. The first notification is
    /// always a snapshot.
    pub fn subscribe(mut self) -> Result<Subscription, Error> {
        self.call::<Subscribe>(Empty {})?;
        Ok(Subscription { stream: self.stream })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Notification {
    /// Replaces everything received before. Sent first, and again whenever this
    /// client read too slowly and missed events.
    Snapshot(Snapshot),
    Event(EngineEvent),
    /// Somebody stopped the engine on purpose, so do not start it again unasked.
    Shutdown,
}

pub struct Subscription {
    stream: BufReader<Stream>,
}

impl Subscription {
    /// Blocks until the next notification. `Error::Disconnected` ends the stream.
    pub fn wait(&mut self) -> Result<Notification, Error> {
        #[derive(Deserialize)]
        struct Message {
            method: String,
            #[serde(default)]
            params: Value,
        }
        loop {
            let message: Message = read_message(&mut self.stream)?.ok_or(Error::Disconnected)?;
            match message.method.as_str() {
                NOTIFY_SNAPSHOT => {
                    return serde_json::from_value(message.params)
                        .map(Notification::Snapshot)
                        .map_err(protocol_error);
                }
                NOTIFY_EVENT => {
                    return serde_json::from_value(message.params)
                        .map(Notification::Event)
                        .map_err(protocol_error);
                }
                NOTIFY_SHUTDOWN => return Ok(Notification::Shutdown),
                // From a newer engine.
                _ => {}
            }
        }
    }
}

fn read_message<T: serde::de::DeserializeOwned>(stream: &mut BufReader<Stream>) -> Result<Option<T>, Error> {
    let mut line = Vec::new();
    if stream.read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    serde_json::from_slice(&line).map(Some).map_err(protocol_error)
}

fn to_value(params: impl serde::Serialize) -> Result<Value, Error> {
    serde_json::to_value(params).map_err(protocol_error)
}

fn protocol_error(error: serde_json::Error) -> Error {
    Error::Protocol(error.to_string())
}

/// The last thing the engine said before it gave up.
fn start_failure(paths: &Paths) -> String {
    let log = fs::read_to_string(paths.log_file()).unwrap_or_default();
    match log.lines().rfind(|line| !line.trim().is_empty()) {
        Some(line) => line.trim_start_matches("ldmd: ").to_owned(),
        None => format!("no answer within {} s", START_TIMEOUT.as_secs()),
    }
}

fn spawn_daemon(paths: &Paths) -> Result<platform::Child, Error> {
    let binary = paths::daemon_binary();
    platform::spawn(&binary, paths)
        .map_err(|error| Error::CannotStart(format!("{}: {error}", binary.display())))
}

/// An engine with its own state directory is a test or a script.
fn is_regular_engine() -> bool {
    std::env::var_os("LDM_STATE_DIR").is_none()
}

pub use platform::create_private_dir;

#[cfg(unix)]
mod platform {
    use std::fs::{self, DirBuilder, OpenOptions};
    use std::io;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
    use std::path::Path;
    pub use std::process::Child;
    use std::process::{Command, Stdio};

    use crate::Paths;

    pub fn spawn(binary: &Path, paths: &Paths) -> io::Result<Child> {
        create_private_dir(&paths.state_dir)?;
        let log = private_file(&paths.log_file())?;
        let mut command = Command::new(binary);
        command.arg("--detach");
        if super::is_regular_engine() {
            command.arg("--notify");
        }
        command
            .env("LDM_STATE_DIR", &paths.state_dir)
            .env("LDM_SOCKET", &paths.socket)
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
    }

    /// Creates `dir` readable by the current user only, tightening it if it exists.
    pub fn create_private_dir(dir: &Path) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
    }

    fn private_file(path: &Path) -> io::Result<fs::File> {
        OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(path)
    }
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::path::Path;

    pub use ldm_windows::process::Process as Child;
    pub use ldm_windows::security::create_private_dir;

    use crate::Paths;

    /// With `--detach` the engine opens its log file itself.
    pub fn spawn(binary: &Path, paths: &Paths) -> io::Result<Child> {
        create_private_dir(&paths.state_dir)?;
        let arguments: &[&str] =
            if super::is_regular_engine() { &["--detach", "--notify"] } else { &["--detach"] };
        let variables =
            [("LDM_STATE_DIR", paths.state_dir.as_os_str()), ("LDM_SOCKET", paths.socket.as_os_str())];
        ldm_windows::process::spawn_detached(binary, arguments, &variables)
    }
}
