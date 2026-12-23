use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, io};

use ldm_ipc::Paths;
use ldm_ipc::client::create_private_dir;
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::time::timeout;

pub use tokio::net::unix::{OwnedReadHalf as Reader, OwnedWriteHalf as Writer};

const LAST_MOMENT: Duration = Duration::from_millis(50);

/// Runs before anything else.
pub fn prepare(detach: bool, _paths: &Paths) -> io::Result<()> {
    if detach {
        // Fails if this process already leads a group, and then it is detached enough.
        let _ = rustix::process::setsid();
    }
    Ok(())
}

pub struct Listener {
    door: Door,
    listener: UnixListener,
}

/// Where new clients come in.
#[derive(Clone)]
pub struct Door(PathBuf);

impl Door {
    /// Clients that have connected before can still be accepted.
    pub fn close(&self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Listener {
    pub async fn bind(socket: &Path) -> io::Result<Self> {
        Ok(Self { door: Door(socket.to_owned()), listener: bind(socket)? })
    }

    pub fn door(&self) -> &Door {
        &self.door
    }

    /// Makes the engine reachable again if somebody has deleted the socket.
    pub fn restore(&mut self) -> io::Result<()> {
        if self.door.0.exists() { Ok(()) } else { self.reopen() }
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.listener = bind(&self.door.0)?;
        Ok(())
    }

    /// Closes the door, unless somebody has come in at the very last moment.
    pub async fn leave(&mut self) -> io::Result<Option<(Reader, Writer)>> {
        self.door.close();
        match timeout(LAST_MOMENT, self.accept()).await {
            Ok(Ok(connection)) => self.reopen().map(|()| Some(connection)),
            _ => Ok(None),
        }
    }

    pub async fn accept(&mut self) -> io::Result<(Reader, Writer)> {
        loop {
            let (stream, _) = self.listener.accept().await?;
            if is_own(&stream) {
                return Ok(stream.into_split());
            }
            eprintln!("refused a connection from another user");
        }
    }
}

fn bind(socket: &Path) -> io::Result<UnixListener> {
    if let Some(directory) = socket.parent() {
        create_private_dir(directory)?;
    }
    // Under another name until only the user may use it.
    let new = socket.with_extension("new");
    let _ = fs::remove_file(&new);
    let listener = UnixListener::bind(&new)?;
    fs::set_permissions(&new, fs::Permissions::from_mode(0o600))?;
    // Also replaces what a killed engine has left behind; a live one would hold the lock.
    fs::rename(&new, socket)?;
    Ok(listener)
}

fn is_own(stream: &UnixStream) -> bool {
    let own = rustix::process::geteuid().as_raw();
    stream.peer_cred().is_ok_and(|peer| peer.uid() == own)
}

/// Requests from the system or the user to end the process.
pub struct Termination {
    terminate: Signal,
    interrupt: Signal,
}

impl Termination {
    pub fn new() -> io::Result<Self> {
        Ok(Self { terminate: signal(SignalKind::terminate())?, interrupt: signal(SignalKind::interrupt())? })
    }

    pub async fn requested(&mut self) {
        tokio::select! {
            _ = self.terminate.recv() => {}
            _ = self.interrupt.recv() => {}
        }
    }
}

/// The Finder only translates the name of this folder; on disk it is always the same.
#[cfg(target_os = "macos")]
pub fn default_download_dir() -> PathBuf {
    env::home_dir().unwrap_or_else(|| PathBuf::from("/")).join("Downloads")
}

#[cfg(not(target_os = "macos"))]
pub fn default_download_dir() -> PathBuf {
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    let config = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    fs::read_to_string(config.join("user-dirs.dirs"))
        .ok()
        .and_then(|text| download_dir_from(&text, &home))
        .unwrap_or_else(|| home.join("Downloads"))
}

/// Reads `XDG_DOWNLOAD_DIR="$HOME/Downloads"`.
#[cfg(not(target_os = "macos"))]
fn download_dir_from(user_dirs: &str, home: &Path) -> Option<PathBuf> {
    let value = user_dirs.lines().find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    let value = value.trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    path.is_absolute().then_some(path)
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn reads_the_download_folder() {
        let parse = |text| download_dir_from(text, Path::new("/home/me"));
        assert_eq!(parse("# x\nXDG_DOWNLOAD_DIR=\"$HOME/Loads\"\n"), Some("/home/me/Loads".into()));
        assert_eq!(parse("XDG_DOWNLOAD_DIR=\"/data/dl\""), Some("/data/dl".into()));
        assert_eq!(parse("XDG_DOWNLOAD_DIR=\"relative\""), None);
        assert_eq!(parse("XDG_MUSIC_DIR=\"$HOME/Music\""), None);
    }
}
