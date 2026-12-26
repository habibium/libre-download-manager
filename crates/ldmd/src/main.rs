//! Background process that runs the download engine and serves the local API.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod notify;
mod run_after;
mod server;
mod system;

#[cfg(unix)]
#[path = "unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod platform;

use std::io;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use ldm_engine::{Engine, EngineConfig};
use ldm_ipc::Paths;
use tokio::time::Instant;

use crate::platform::{Listener, Termination};
use crate::server::Server;
use crate::system::Computer;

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
    #[cfg(windows)]
    platform::find_console();
    let options = match parse_options() {
        Ok(Some(options)) => options,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ldmd: {error}");
            return ExitCode::from(2);
        }
    };
    let paths = Paths::from_env();
    let result = platform::prepare(options.detach, &paths).and_then(|()| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(MAX_BLOCKING_THREADS)
            .enable_all()
            .build()?
            .block_on(run(options, paths))
    });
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

/// `LDM_TORRENT_NODES` replaces the public nodes that lead into the DHT, separated by commas. With an
/// empty one, only trackers and links tell about other users, which is what tests need.
#[cfg(feature = "torrents")]
fn torrent_options() -> ldm_torrent::Options {
    match std::env::var("LDM_TORRENT_NODES") {
        Ok(nodes) => ldm_torrent::Options {
            bootstrap: nodes.split(',').filter(|node| !node.is_empty()).map(str::to_owned).collect(),
            local_discovery: false,
        },
        Err(_) => ldm_torrent::Options::default(),
    }
}

async fn run(options: Options, paths: Paths) -> io::Result<()> {
    #[cfg_attr(not(any(feature = "torrents", feature = "videos")), expect(unused_mut))]
    let mut config = EngineConfig::new(&paths.state_dir, platform::default_download_dir());
    #[cfg(feature = "torrents")]
    {
        config.torrents = Some(Arc::new(ldm_torrent::Client::new(torrent_options())));
    }
    #[cfg(feature = "videos")]
    {
        config.media = Some(Arc::new(ldm_media::Client::default()));
    }
    // Also takes the lock that makes this the only engine for these paths.
    let engine = Engine::open(config).await.map_err(io::Error::other)?;
    if options.notify {
        tokio::spawn(notify::run(engine.clone()));
    }
    let computer: Arc<dyn Computer> =
        if paths.are_regular() { Arc::new(system::Own) } else { Arc::new(system::Isolated) };
    tokio::spawn(system::run(engine.clone(), computer));
    tokio::spawn(run_after::run(engine.clone()));
    let mut listener = Listener::bind(&paths.socket).await?;
    let server = Arc::new(Server::new(engine.clone(), listener.door().clone()));
    let mut termination = Termination::new()?;
    let mut idle_since = Instant::now();
    let check = options.idle_exit.map_or(MAX_CHECK_INTERVAL, |limit| (limit / 4).min(MAX_CHECK_INTERVAL));

    loop {
        tokio::select! {
            connection = listener.accept() => match connection {
                Ok(connection) => server.clone().serve(connection),
                Err(error) => {
                    eprintln!("cannot accept a connection: {error}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            () = server.shut_down.notified() => return Ok(()),
            () = termination.requested() => break,
            () = tokio::time::sleep(check), if !server.is_stopping() => {
                // Unreachable, it would also keep others from starting another engine.
                listener.restore()?;
                if server.has_clients() || engine.is_busy() {
                    idle_since = Instant::now();
                } else if options.idle_exit.is_some_and(|limit| idle_since.elapsed() >= limit) {
                    match listener.leave().await? {
                        Some(connection) => server.clone().serve(connection),
                        None => return Ok(()),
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
