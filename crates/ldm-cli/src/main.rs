mod add;
mod args;
mod calendar;
mod chart;
mod follow;
mod look;
mod output;
mod platform;
mod report;
mod show;
mod torrent;
mod tui;

use std::io::{self, BufWriter, ErrorKind, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use std::{env, fmt, thread};

use ldm_ipc::protocol::*;
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, Settings, SettingsPatch};
use ldm_ipc::{Client, Error as IpcError, Paths};

use args::{Command, Key, Targets};
use output::{clean, priority_name};
use platform::Process;
use report::limit_text;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub enum Error {
    Usage(String),
    Failed(String),
    Engine(IpcError),
    /// Standard output is gone.
    Output(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) | Self::Failed(message) => f.write_str(message),
            Self::Engine(IpcError::Io(error))
                if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                f.write_str("the download engine does not answer")
            }
            Self::Engine(IpcError::Rpc(error)) => f.write_str(&explain(error)),
            Self::Engine(error) => f.write_str(&clean(&error.to_string())),
            Self::Output(error) => write!(f, "cannot write the output: {error}"),
        }
    }
}

impl From<IpcError> for Error {
    fn from(error: IpcError) -> Self {
        Self::Engine(error)
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Output(error)
    }
}

impl From<lexopt::Error> for Error {
    fn from(error: lexopt::Error) -> Self {
        Self::Usage(error.to_string())
    }
}

/// What the engine says, or more where that does not help.
pub fn explain(error: &RpcError) -> String {
    if error.code == error_code::METHOD_NOT_FOUND {
        return "the download engine cannot do this. If it still runs from before an update, \
                'ldm stop' ends it, and the next command starts the new one"
            .into();
    }
    clean(&error.message)
}

pub fn no_download(id: DownloadId) -> Error {
    Error::Failed(format!("no download {id}; 'ldm list' shows them"))
}

fn main() -> ExitCode {
    let result = args::parse(env::args_os().skip(1)).map_err(Error::from).and_then(run);
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(Error::Output(error)) if error.kind() == ErrorKind::BrokenPipe => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("ldm: {error}");
            ExitCode::from(if matches!(error, Error::Usage(_)) { 2 } else { 1 })
        }
    }
}

/// `Ok(false)` when some part failed that has already been reported.
fn run(command: Command) -> Result<bool, Error> {
    let mut out = BufWriter::new(io::stdout().lock());
    let mut ok = true;
    match command {
        Command::Help(text) => out.write_all(text.as_bytes())?,
        Command::Version => writeln!(out, "ldm {}", env!("CARGO_PKG_VERSION"))?,
        Command::Start if !tui::is_possible() => out.write_all(args::HELP.as_bytes())?,
        Command::Start => {
            drop(out);
            return tui::run(Vec::new()).map(|()| true);
        }
        Command::Tui(links) => {
            drop(out);
            return tui::run(links).map(|()| true);
        }
        Command::Add(options) => {
            // `follow` writes to standard output itself.
            drop(out);
            return add::add(*options);
        }
        Command::Follow(ids) => {
            drop(out);
            return follow::follow(connect()?, &ids);
        }
        Command::List { json } => {
            let downloads = connect()?.call::<List>(Empty {})?;
            if json {
                print_json(&mut out, &downloads)?;
            } else {
                output::table(&downloads, &mut out)?;
            }
        }
        Command::Info { id, json } => show::info(id, json, &mut out)?,
        Command::Files { target, select, json } => show::files(target, select, json, &mut out)?,
        Command::Stats { days, json } => show::stats(days, json, &mut out)?,
        Command::Priority(ids, priority) => {
            let done = format!("{} priority for", priority_name(priority));
            ok = for_each(&ids, &mut out, &done, |client, id| {
                client.call::<SetPriority>(SetPriorityParams { id, priority })
            })?;
        }
        Command::CompleteIds => show::complete_ids(&mut out)?,
        Command::Pause(Targets::All) => {
            connect()?.call::<PauseAll>(Empty {})?;
            writeln!(out, "Paused all downloads.")?;
        }
        Command::Pause(Targets::Ids(ids)) => {
            ok = for_each(&ids, &mut out, "Paused", |client, id| client.call::<Pause>(Id { id }))?;
        }
        Command::Resume(Targets::All) => {
            connect()?.call::<ResumeAll>(Empty {})?;
            writeln!(out, "Resumed all paused downloads.")?;
        }
        Command::Resume(Targets::Ids(ids)) => {
            ok = for_each(&ids, &mut out, "Resumed", |client, id| client.call::<Resume>(Id { id }))?;
        }
        Command::Cancel(targets) => {
            let ids = match targets {
                Targets::Ids(ids) => ids,
                Targets::All => unfinished(&mut connect()?)?,
            };
            if ids.is_empty() {
                writeln!(out, "Nothing to cancel.")?;
            } else {
                ok = for_each(&ids, &mut out, "Cancelled", |client, id| client.call::<Cancel>(Id { id }))?;
            }
        }
        Command::Remove { ids, delete_file } => {
            ok = for_each(&ids, &mut out, "Removed", |client, id| {
                let info = client.call::<Get>(Id { id })?;
                client.call::<RemoveDownload>(Remove { id, delete_file })?;
                Ok(info)
            })?;
        }
        Command::Limit { id, speed } => {
            let limited = connect()?.call::<SetSpeedLimit>(SpeedLimit { id, speed_limit: speed });
            let info = limited.map_err(|error| about(id, error))?;
            writeln!(out, "{}: {}", clean(&info.filename), limit_text(info.speed_limit))?;
        }
        Command::Clear => {
            connect()?.call::<ClearFinished>(Empty {})?;
            writeln!(out, "Cleared the finished downloads. The files stay on disk.")?;
        }
        Command::ShowSettings { key, json } => {
            let settings = connect()?.call::<GetSettings>(Empty {})?;
            match key {
                Some(key) => writeln!(out, "{}", setting_text(&settings, key))?,
                None if json => print_json(&mut out, &settings)?,
                None => {
                    for key in Key::ALL {
                        writeln!(out, "{:<14}  {}", key.name(), setting_text(&settings, key))?;
                    }
                }
            }
        }
        Command::ChangeSetting(key, value) => {
            let mut patch = key.patch(&value)?;
            if let Some(directory) = &mut patch.download_dir {
                *directory = add::absolute(directory)?;
            }
            let settings = connect()?.call::<UpdateSettings>(patch.clone())?;
            writeln!(out, "{}  {}", key.name(), setting_text(&settings, key))?;
            if !applied(&patch, &settings) {
                eprintln!("ldm: '{}' is out of range, the closest possible value was set", clean(&value));
            }
        }
        Command::Stop => writeln!(out, "{}", stop()?)?,
    }
    out.flush()?;
    Ok(ok)
}

pub fn print_json(out: &mut impl Write, value: &impl serde::Serialize) -> io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, value).map_err(io::Error::from)?;
    writeln!(out)
}

/// An error of a call about a single download.
pub fn about(id: DownloadId, error: IpcError) -> Error {
    match error {
        IpcError::Rpc(error) if error.code == error_code::NOT_FOUND => no_download(id),
        error => error.into(),
    }
}

pub fn connect() -> Result<Client, Error> {
    let mut client = Client::connect_or_start(&Paths::from_env())?;
    client.set_timeout(Some(CALL_TIMEOUT)).map_err(IpcError::from)?;
    let info = client.call::<Info>(Empty {})?;
    if info.protocol != PROTOCOL_VERSION {
        return Err(Error::Failed(format!(
            "the running download engine is version {}, which does not match this command. \
             Run 'ldm stop' and try again",
            info.version
        )));
    }
    Ok(client)
}

fn for_each(
    ids: &[DownloadId],
    out: &mut impl Write,
    done: &str,
    mut action: impl FnMut(&mut Client, DownloadId) -> Result<DownloadInfo, IpcError>,
) -> Result<bool, Error> {
    let mut client = connect()?;
    let mut ok = true;
    for &id in ids {
        match action(&mut client, id) {
            Ok(info) => writeln!(out, "{done} {id}: {}", clean(&info.filename))?,
            Err(IpcError::Rpc(error)) => {
                match error.code {
                    error_code::NOT_FOUND => eprintln!("ldm: {}", no_download(id)),
                    _ => eprintln!("ldm: {id}: {}", explain(&error)),
                }
                ok = false;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(ok)
}

fn unfinished(client: &mut Client) -> Result<Vec<DownloadId>, Error> {
    let downloads = client.call::<List>(Empty {})?;
    let wanted = |info: &&DownloadInfo| info.state.can_cancel() && info.state != DownloadState::Failed;
    Ok(downloads.iter().filter(wanted).map(|info| info.id).collect())
}

fn setting_text(settings: &Settings, key: Key) -> String {
    match key {
        Key::DownloadDir => clean(&settings.download_dir.to_string_lossy()),
        Key::Connections => settings.connections.to_string(),
        Key::MaxConcurrent => settings.max_concurrent.to_string(),
        Key::SpeedLimit => limit_text(settings.speed_limit),
        Key::MaxRetries => settings.max_retries.to_string(),
        Key::Mirrors => switch_text(settings.use_mirrors).into(),
        Key::GithubProxies if settings.github_proxies.is_empty() => "none".into(),
        Key::GithubProxies => clean(&settings.github_proxies.join(",")),
        Key::UploadLimit => limit_text(settings.upload_limit),
        Key::SeedRatio => format!("{}%", settings.seed_ratio),
        Key::TorrentPort if settings.torrent_port == 0 => "any".into(),
        Key::TorrentPort => settings.torrent_port.to_string(),
        Key::TorrentUpnp => switch_text(settings.torrent_upnp).into(),
    }
}

fn switch_text(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The engine clamps numbers to what it supports.
fn applied(patch: &SettingsPatch, settings: &Settings) -> bool {
    patch.connections.is_none_or(|value| value == settings.connections)
        && patch.max_concurrent.is_none_or(|value| value == settings.max_concurrent)
        && patch.max_retries.is_none_or(|value| value == settings.max_retries)
        && patch.seed_ratio.is_none_or(|value| value == settings.seed_ratio)
}

/// Returns once the engine process is gone, so that it can be replaced or started again.
fn stop() -> Result<&'static str, Error> {
    let mut client = match Client::connect(&Paths::from_env().socket) {
        Ok(client) => client,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
            return Ok("The download engine is not running.");
        }
        Err(error) => return Err(IpcError::from(error).into()),
    };
    client.set_timeout(Some(STOP_TIMEOUT)).map_err(IpcError::from)?;
    let info = client.call::<Info>(Empty {})?;
    let mut process = Process::new(info.pid);
    match client.call::<Shutdown>(Empty {}) {
        Ok(_) | Err(IpcError::Disconnected) => {}
        Err(error) => return Err(error.into()),
    }
    let deadline = Instant::now() + STOP_TIMEOUT;
    while !process.has_ended() {
        if Instant::now() >= deadline {
            return Err(Error::Failed(format!(
                "the download engine (process {}) is still shutting down",
                info.pid
            )));
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok("Stopped the download engine.")
}
