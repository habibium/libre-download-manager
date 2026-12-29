//! Where the engine keeps its socket and state.

#[cfg(windows)]
#[path = "paths_windows.rs"]
mod windows;

use std::env;
#[cfg(not(windows))]
use std::path::Path;
use std::path::PathBuf;

const APP: &str = "libre-download-manager";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub socket: PathBuf,
    /// Holds cookies of unfinished downloads: must stay private to the user.
    pub state_dir: PathBuf,
}

impl Paths {
    #[cfg(windows)]
    pub fn from_env() -> Self {
        windows::from_env()
    }

    /// `LDM_STATE_DIR` and `LDM_SOCKET` override the defaults, e.g. for tests.
    #[cfg(not(windows))]
    pub fn from_env() -> Self {
        let state_dir = dir_from("LDM_STATE_DIR").unwrap_or_else(default_state_dir);
        let socket = dir_from("LDM_SOCKET").unwrap_or_else(|| match runtime_dir() {
            // An isolated state directory must not end up talking to the regular engine.
            Some(runtime) if env::var_os("LDM_STATE_DIR").is_none() => runtime.join(APP).join("engine.sock"),
            _ => state_dir.join("engine.sock"),
        });
        Self { socket, state_dir }
    }

    /// Those of the user, and not of a test or a script. Clients also name the usual folder when they start
    /// the engine, so a variable alone does not say anything.
    pub fn are_regular(&self) -> bool {
        self.state_dir == default_state_dir()
    }

    pub fn log_file(&self) -> PathBuf {
        self.state_dir.join("engine.log")
    }
}

#[cfg(windows)]
use windows::default_state_dir;

#[cfg(not(windows))]
fn default_state_dir() -> PathBuf {
    state_home().join(APP)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn state_home() -> PathBuf {
    dir_from("XDG_STATE_HOME")
        .or_else(|| dir_from("HOME").map(|home| home.join(".local/state")))
        .unwrap_or_else(env::temp_dir)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn runtime_dir() -> Option<PathBuf> {
    dir_from("XDG_RUNTIME_DIR")
}

#[cfg(target_os = "macos")]
fn state_home() -> PathBuf {
    env::home_dir().map_or_else(env::temp_dir, |home| home.join("Library/Application Support"))
}

/// The socket lives next to the state: `$TMPDIR` is not the same for every way to start a program.
#[cfg(target_os = "macos")]
fn runtime_dir() -> Option<PathBuf> {
    None
}

fn dir_from(variable: &str) -> Option<PathBuf> {
    env::var_os(variable).map(PathBuf::from).filter(|path| path.is_absolute())
}

/// `LDM_DAEMON`, then next to the running program, then `PATH`.
pub fn daemon_binary() -> PathBuf {
    if let Some(path) = dir_from("LDM_DAEMON") {
        return path;
    }
    #[cfg(windows)]
    return windows::daemon_binary();
    #[cfg(not(windows))]
    env::current_exe()
        .ok()
        // On macOS this may be a link, like the one that makes `ldm` a command.
        .map(|exe| if cfg!(target_os = "macos") { exe.canonicalize().unwrap_or(exe) } else { exe })
        .and_then(|exe| exe.parent().map(|dir| dir.join("ldmd")))
        .filter(|path| Path::is_file(path))
        .unwrap_or_else(|| PathBuf::from("ldmd"))
}
