mod access;
mod add;
mod advice;
mod args;
mod calendar;
mod category;
mod change;
mod chart;
mod follow;
mod help;
mod links;
mod look;
mod output;
mod plans;
mod platform;
mod report;
mod secret;
mod settings;
mod show;
mod torrent;
mod tui;
mod video;

use std::io::{self, BufWriter, ErrorKind, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use std::{env, fmt, thread};

use ldm_ipc::protocol::*;
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, Settings};
use ldm_ipc::{Client, Error as IpcError, Paths};

use args::{Command, Targets};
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
        Command::Help(help) => out.write_all(help.text().as_bytes())?,
        Command::Version => writeln!(out, "ldm {}", env!("CARGO_PKG_VERSION"))?,
        Command::Start if !tui::is_possible() => out.write_all(help::MAIN.as_bytes())?,
        // These write to standard output themselves.
        Command::Start | Command::Tui(_) | Command::Follow(_) => {
            drop(out);
            return match command {
                Command::Follow(ids) => follow::follow(connect()?, &ids),
                Command::Tui(links) => tui::run(links).map(|()| true),
                _ => tui::run(Vec::new()).map(|()| true),
            };
        }
        Command::Add(options) => {
            drop(out);
            return add::add(*options);
        }
        Command::Video(options) => {
            drop(out);
            return video::video(*options);
        }
        Command::Links(options) => {
            drop(out);
            return links::links(*options);
        }
        Command::List { json: true } => {
            let downloads = connect()?.call::<List>(Empty {})?.into_iter();
            print_json(&mut out, &downloads.map(output::without_password).collect::<Vec<_>>())?;
        }
        Command::List { json: false } => {
            let snapshot = plans::snapshot()?;
            output::table(&snapshot.downloads, &mut out)?;
            let notes = plans::notes(&snapshot, calendar::now());
            if !notes.is_empty() {
                writeln!(out, "\n{}", notes.join("\n"))?;
            }
        }
        Command::Info { id, json } => show::info(id, json, &mut out)?,
        Command::Files { target, select, json } => show::files(target, select, json, &mut out)?,
        Command::Stats { days, json } => show::stats(days, json, &mut out)?,
        Command::Complete(what) => show::complete(what, &mut out)?,
        Command::Priority(ids, priority) => {
            let done = format!("{} priority for", priority_name(priority));
            ok = change_each(&ids, &mut out, &done, |client, id| {
                client.call::<SetPriority>(SetPriorityParams { id, priority })
            })?;
        }
        Command::Pause(Targets::All) => {
            connect()?.call::<PauseAll>(Empty {})?;
            writeln!(out, "Paused all downloads.")?;
        }
        Command::Pause(Targets::Ids(ids)) => {
            ok = change_each(&ids, &mut out, "Paused", |client, id| client.call::<Pause>(Id { id }))?;
        }
        Command::Resume(Targets::All) => {
            connect()?.call::<ResumeAll>(Empty {})?;
            writeln!(out, "Resumed all paused downloads.")?;
        }
        Command::Resume(Targets::Ids(ids)) => {
            ok = change_each(&ids, &mut out, "Resumed", |client, id| client.call::<Resume>(Id { id }))?;
        }
        Command::Cancel(targets) => {
            let ids = match targets {
                Targets::Ids(ids) => ids,
                Targets::All => unfinished(&mut connect()?)?,
            };
            if ids.is_empty() {
                writeln!(out, "Nothing to cancel.")?;
            } else {
                ok = change_each(&ids, &mut out, "Cancelled", |client, id| client.call::<Cancel>(Id { id }))?;
            }
        }
        Command::Remove { ids, delete_file } => {
            ok = change_each(&ids, &mut out, "Removed", |client, id| {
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
        Command::Rename(id, name) => change::rename(id, name, &mut out)?,
        Command::Move(ids, folder) => ok = change::move_to(&ids, &folder, &mut out)?,
        Command::Renew(id, link) => change::renew(id, link, &mut out)?,
        Command::Unpack(ids) => ok = change::unpack(&ids, &mut out)?,
        Command::StartAt(ids, when) => ok = change::start(&ids, &when, &mut out)?,
        Command::Queue(id, to) => change::queue(id, to, &mut out)?,
        Command::Slow { on, json } => plans::change_slow(on, json, &mut out)?,
        Command::WhenDone { action, json } => plans::change_when_done(action, json, &mut out)?,
        Command::Clear => {
            connect()?.call::<ClearFinished>(Empty {})?;
            writeln!(out, "Cleared the finished downloads. The files stay on disk.")?;
        }
        Command::ShowSettings { key, json } => {
            let settings = connect()?.call::<GetSettings>(Empty {})?;
            match key {
                Some(key) => writeln!(out, "{}", key.text(&settings))?,
                None if json => print_json(&mut out, &settings::to_json(&settings))?,
                None => show_settings(&settings, &mut out)?,
            }
        }
        Command::ChangeSetting(key, value) => {
            let mut client = connect()?;
            let mut patch =
                key.patch(&value, &client.call::<GetSettings>(Empty {})?).map_err(Error::Usage)?;
            if let Some(directory) = &mut patch.download_dir {
                *directory = add::absolute(directory)?;
            }
            let settings = client.call::<UpdateSettings>(patch.clone())?;
            writeln!(out, "{}  {}", key.name(), key.text(&settings))?;
            if !settings::is_applied(&patch, &settings) {
                eprintln!("ldm: '{}' is out of range, the closest possible value was set", clean(&value));
            }
        }
        Command::Categories { json } => category::list(json, &mut out)?,
        Command::ChangeCategory(name, change) => category::change(&name, change, &mut out)?,
        Command::Logins { json } => access::list_logins(json, &mut out)?,
        Command::SaveLogin { host, user, password } => access::save_login(host, user, password, &mut out)?,
        Command::RemoveLogin(host) => access::remove_login(host, &mut out)?,
        Command::ShowProxy { json } => access::show_proxy(json, &mut out)?,
        Command::ChangeProxy { value, except } => access::change_proxy(value, except, &mut out)?,
        Command::VideoTools { action, json } => video::tools(action, json, &mut out)?,
        Command::Stop => writeln!(out, "{}", stop()?)?,
    }
    out.flush()?;
    Ok(ok)
}

fn show_settings(settings: &Settings, out: &mut impl Write) -> io::Result<()> {
    let look = show::page().look;
    for (title, keys) in settings::GROUPS {
        writeln!(out, "{}", look.paint(&report::heading(title, "")))?;
        for key in keys {
            writeln!(out, "  {:<17}  {}", key.name(), key.text(settings))?;
        }
        writeln!(out)?;
    }
    let names: Vec<String> = settings.categories.iter().map(|category| clean(&category.name)).collect();
    writeln!(out, "Categories: {}. 'ldm category' tells more", names.join(", "))
}

pub fn print_json(out: &mut impl Write, value: &impl serde::Serialize) -> io::Result<()> {
    let json = serde_json::to_string_pretty(value).map_err(io::Error::from)?;
    writeln!(out, "{}", output::escape_hidden(&json))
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

fn change_each(
    ids: &[DownloadId],
    out: &mut impl Write,
    done: &str,
    mut action: impl FnMut(&mut Client, DownloadId) -> Result<DownloadInfo, IpcError>,
) -> Result<bool, Error> {
    for_each(ids, out, |client, id| {
        action(client, id).map(|info| format!("{done} {id}: {}", clean(&info.filename)))
    })
}

/// The action says what it has done.
pub fn for_each(
    ids: &[DownloadId],
    out: &mut impl Write,
    mut action: impl FnMut(&mut Client, DownloadId) -> Result<String, IpcError>,
) -> Result<bool, Error> {
    let mut client = connect()?;
    let mut ok = true;
    for &id in ids {
        match action(&mut client, id) {
            Ok(done) => {
                writeln!(out, "{done}")?;
                // The next one may take long.
                out.flush()?;
            }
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
