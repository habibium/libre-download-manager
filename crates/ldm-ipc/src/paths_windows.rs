use std::env;
use std::path::PathBuf;

use ldm_windows::{folders, security};

use super::{APP, Paths, dir_from};

const DAEMON: &str = "ldmd.exe";

/// The socket is the name of a pipe. It stays empty, which nobody can connect to, where the
/// default would lead an isolated state directory to the regular engine.
pub fn from_env() -> Paths {
    let own_state = env::var_os("LDM_STATE_DIR")
        .filter(|dir| !dir.is_empty())
        .and_then(|dir| std::path::absolute(dir).ok());
    let socket = match env::var_os("LDM_SOCKET").filter(|socket| !socket.is_empty()) {
        Some(socket) => socket.into(),
        None if env::var_os("LDM_STATE_DIR").is_some() => PathBuf::new(),
        None => {
            security::current_user().map(|user| format!(r"\\.\pipe\{APP}-{user}").into()).unwrap_or_default()
        }
    };
    Paths { socket, state_dir: own_state.unwrap_or_else(default_state_dir) }
}

pub fn default_state_dir() -> PathBuf {
    dir_from("LOCALAPPDATA").or_else(folders::local_app_data).unwrap_or_else(env::temp_dir).join(APP)
}

/// Next to the running program, then in `PATH`, but never in the current folder, which the
/// system would search on its own.
pub fn daemon_binary() -> PathBuf {
    let own_folder = env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    let path = env::var_os("PATH").unwrap_or_default();
    own_folder
        .into_iter()
        .chain(env::split_paths(&path).filter(|folder| folder.is_absolute()))
        .map(|folder| folder.join(DAEMON))
        .find(|program| program.is_file())
        .unwrap_or_else(|| PathBuf::from(DAEMON))
}
