//! Background process that runs the download engine and serves the local API.

mod notify;
mod server;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use std::{env, fs, io};

use ldm_engine::{Engine, EngineConfig};
use ldm_ipc::Paths;
use ldm_ipc::client::create_private_dir;
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::{Instant, timeout};

use crate::server::Server;

/// Leaves room for slow DNS lookups next to disk writes.
const MAX_BLOCKING_THREADS: usize = 32;

const MAX_CHECK_INTERVAL: Duration = Duration::from_secs(30);

const HELP: &str = "\
Usage: ldmd [OPTIONS]

Runs the download engine. The app, the ldm command and the browser extension
start it when they need it, so there is usually no reason to run it by hand.

Options:
      --detach           Leave the terminal session of the caller
      --idle-exit SECS   Exit after this time without clients and unfinished
                         downloads; 0 keeps running [default: 120]
      --notify           Show a desktop notification when a download ends
  -h, --help             Show this help
  -V, --version          Show the version
";

struct Options {
    detach: bool,
    notify: bool,
    idle_exit: Option<Duration>,
}

fn main() -> ExitCode {
    let options = match parse_options() {
        Ok(Some(options)) => options,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ldmd: {error}");
            return ExitCode::from(2);
        }
    };
    if options.detach {
        // Fails if this process already leads a group, and then it is detached enough.
        let _ = rustix::process::setsid();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(MAX_BLOCKING_THREADS)
        .enable_all()
        .build();
    let result = runtime.and_then(|runtime| runtime.block_on(run(options)));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ldmd: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_options() -> Result<Option<Options>, lexopt::Error> {
    use lexopt::prelude::*;

    let mut options = Options { detach: false, notify: false, idle_exit: Some(Duration::from_secs(120)) };
    let mut parser = lexopt::Parser::from_env();
    while let Some(argument) = parser.next()? {
        match argument {
            Long("detach") => options.detach = true,
            Long("notify") => options.notify = true,
            Long("idle-exit") => {
                let seconds: u64 = parser.value()?.parse()?;
                options.idle_exit = (seconds > 0).then(|| Duration::from_secs(seconds));
            }
            Short('h') | Long("help") => {
                print!("{HELP}");
                return Ok(None);
            }
            Short('V') | Long("version") => {
                println!("ldmd {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            _ => return Err(argument.unexpected()),
        }
    }
    Ok(Some(options))
}

async fn run(options: Options) -> io::Result<()> {
    let paths = Paths::from_env();
    let config = EngineConfig::new(&paths.state_dir, default_download_dir());
    // Also takes the lock that makes this the only engine for these paths.
    let engine = Engine::open(config).await.map_err(io::Error::other)?;
    if options.notify {
        tokio::spawn(notify::run(engine.clone()));
    }
    let server = Arc::new(Server::new(engine.clone(), paths.socket.clone()));
    let mut listener = bind(&paths.socket)?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut idle_since = Instant::now();
    let check = options.idle_exit.map_or(MAX_CHECK_INTERVAL, |limit| (limit / 4).min(MAX_CHECK_INTERVAL));

    loop {
        tokio::select! {
            connection = listener.accept() => match connection {
                Ok((stream, _)) => accept(&server, stream),
                Err(error) => {
                    eprintln!("cannot accept a connection: {error}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            () = server.shut_down.notified() => return Ok(()),
            _ = terminate.recv() => break,
            _ = interrupt.recv() => break,
            () = tokio::time::sleep(check), if !server.is_stopping() => {
                if !paths.socket.exists() {
                    // Without it nobody could reach this engine or start another.
                    listener = bind(&paths.socket)?;
                }
                if server.has_clients() || engine.is_busy() {
                    idle_since = Instant::now();
                } else if options.idle_exit.is_some_and(|limit| idle_since.elapsed() >= limit) {
                    // Somebody may have connected in this very moment.
                    let _ = fs::remove_file(&paths.socket);
                    match timeout(Duration::from_millis(50), listener.accept()).await {
                        Ok(Ok((stream, _))) => {
                            listener = bind(&paths.socket)?;
                            accept(&server, stream);
                        }
                        _ => return Ok(()),
                    }
                }
            }
        }
        if server.has_clients() {
            idle_since = Instant::now();
        }
    }
    server.stop_engine().await;
    Ok(())
}

fn bind(socket: &Path) -> io::Result<UnixListener> {
    if let Some(directory) = socket.parent() {
        create_private_dir(directory)?;
    }
    // Left behind by a killed engine; a live one would hold the lock.
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(listener)
}

fn accept(server: &Arc<Server>, stream: UnixStream) {
    let own = rustix::process::geteuid().as_raw();
    match stream.peer_cred() {
        Ok(peer) if peer.uid() == own => server.clone().serve(stream),
        _ => eprintln!("refused a connection from another user"),
    }
}

/// The Finder only translates the name of this folder; on disk it is always the same.
#[cfg(target_os = "macos")]
fn default_download_dir() -> PathBuf {
    env::home_dir().unwrap_or_else(|| PathBuf::from("/")).join("Downloads")
}

#[cfg(not(target_os = "macos"))]
fn default_download_dir() -> PathBuf {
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
