mod args;
mod follow;
mod output;
mod platform;

use std::io::{self, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};
use std::{env, fmt, fs, thread};

use ldm_ipc::protocol::*;
use ldm_ipc::types::{AddRequest, DownloadId, DownloadInfo, DownloadState, Settings, SettingsPatch, format};
use ldm_ipc::{Client, Error as IpcError, Paths};

use args::{Command, Key, Targets, Text};
use output::clean;
use platform::Process;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_TIMEOUT: Duration = Duration::from_secs(20);
/// Far above any real header, far below what could fill the memory.
const MAX_TEXT_BYTES: u64 = 256 * 1024;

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
        Command::Add(options) => {
            // `follow` writes to standard output itself.
            drop(out);
            return add(options);
        }
        Command::Follow(ids) => {
            drop(out);
            return follow::follow(connect()?, &ids);
        }
        Command::List { json } => {
            let downloads = connect()?.call::<List>(Empty {})?;
            if json {
                serde_json::to_writer_pretty(&mut out, &downloads).map_err(io::Error::from)?;
                writeln!(out)?;
            } else {
                output::table(&downloads, &mut out)?;
            }
        }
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
            let info = connect()?.call::<SetSpeedLimit>(SpeedLimit { id, speed_limit: speed })?;
            writeln!(out, "{}: {}", clean(&info.filename), limit_text(info.speed_limit))?;
        }
        Command::Clear => {
            connect()?.call::<ClearFinished>(Empty {})?;
            writeln!(out, "Cleared the finished downloads. The files stay on disk.")?;
        }
        Command::ShowSettings(key) => {
            let settings = connect()?.call::<GetSettings>(Empty {})?;
            match key {
                Some(key) => writeln!(out, "{}", setting_text(&settings, key))?,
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
                *directory = absolute(directory)?;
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

fn connect() -> Result<Client, Error> {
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
                eprintln!("ldm: {id}: {}", clean(&error.message));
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

fn add(options: args::Add) -> Result<bool, Error> {
    let request = request_template(&options)?;
    let mut client = connect()?;
    let mut ids = Vec::new();
    for url in &options.urls {
        match client.call::<Add>(AddRequest { url: url.clone(), ..request.clone() }) {
            Ok(info) => {
                let mut out = io::stdout().lock();
                writeln!(out, "Added {}: {}", info.id, clean(&info.path().to_string_lossy()))?;
                ids.push(info.id);
            }
            Err(IpcError::Rpc(error)) => eprintln!("ldm: {}: {}", clean(url), clean(&error.message)),
            Err(error) => return Err(error.into()),
        }
    }
    let all_added = ids.len() == options.urls.len();
    let all_completed = !options.follow || ids.is_empty() || follow::follow(client, &ids)?;
    Ok(all_added && all_completed)
}

fn request_template(options: &args::Add) -> Result<AddRequest, Error> {
    let mut request = AddRequest {
        referrer: options.referer.clone(),
        user_agent: options.user_agent.clone(),
        connections: options.connections,
        speed_limit: options.limit,
        start_paused: options.paused,
        ..AddRequest::default()
    };

    let mut directory = options.directory.clone();
    if let Some(output) = &options.output {
        let is_directory = output.to_string_lossy().ends_with(std::path::is_separator);
        let name = output.file_name().filter(|_| !is_directory);
        let name =
            name.ok_or_else(|| Error::Usage("--output needs a file name; use --dir for a directory".into()))?;
        let name = name.to_str().ok_or_else(|| Error::Usage("the file name is not valid UTF-8".into()))?;
        request.filename = Some(name.to_owned());
        if let Some(parent) = output.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            directory = Some(directory.unwrap_or_default().join(parent));
        }
    }
    request.directory = directory.as_deref().map(absolute).transpose()?;

    for text in &options.headers {
        for line in read(text)?.lines().filter(|line| !line.trim().is_empty()) {
            let (name, value) = split_header(line)?;
            // The engine sends these only where they belong, unlike an extra header.
            match name.to_ascii_lowercase().as_str() {
                "cookie" => request.cookies = Some(value),
                "referer" => request.referrer = Some(value),
                "user-agent" => request.user_agent = Some(value),
                _ => request.headers.push((name, value)),
            }
        }
    }
    if let Some(cookie) = &options.cookie {
        request.cookies = Some(cookie_value(&read(cookie)?)?);
    }
    Ok(request)
}

fn split_header(line: &str) -> Result<(String, String), Error> {
    match line.split_once(':') {
        Some((name, value)) if !name.trim().is_empty() => Ok((name.trim().into(), value.trim().into())),
        // Does not repeat the text, which may be secret.
        _ => Err(Error::Usage("headers must look like 'Name: value'".into())),
    }
}

fn cookie_value(text: &str) -> Result<String, Error> {
    let text = text.trim();
    let is_header = text.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("cookie:"));
    let value = if is_header { text[7..].trim() } else { text };
    if value.is_empty() || value.contains(['\n', '\r', '\t']) {
        return Err(Error::Usage("cookies must be a single line such as 'name=value; name2=value2'".into()));
    }
    Ok(value.to_owned())
}

fn read(text: &Text) -> Result<String, Error> {
    let (name, source): (String, Box<dyn Read>) = match text {
        Text::Inline(value) => return Ok(value.clone()),
        Text::Stdin => ("standard input".into(), Box::new(io::stdin())),
        Text::File(path) => {
            let name = path.display().to_string();
            let file = fs::File::open(path).map_err(|error| Error::Failed(format!("{name}: {error}")))?;
            (name, Box::new(file))
        }
    };
    let mut value = String::new();
    let size = source
        .take(MAX_TEXT_BYTES + 1)
        .read_to_string(&mut value)
        .map_err(|error| Error::Failed(format!("{name}: {error}")))?;
    if size as u64 > MAX_TEXT_BYTES {
        return Err(Error::Failed(format!("{name}: too large for a header")));
    }
    Ok(value)
}

fn absolute(path: &Path) -> Result<PathBuf, Error> {
    if path.to_str().is_none() {
        return Err(Error::Usage("the directory name is not valid UTF-8".into()));
    }
    std::path::absolute(path).map_err(|error| Error::Failed(format!("{}: {error}", path.display())))
}

fn setting_text(settings: &Settings, key: Key) -> String {
    match key {
        Key::DownloadDir => clean(&settings.download_dir.to_string_lossy()),
        Key::Connections => settings.connections.to_string(),
        Key::MaxConcurrent => settings.max_concurrent.to_string(),
        Key::SpeedLimit => limit_text(settings.speed_limit),
        Key::MaxRetries => settings.max_retries.to_string(),
    }
}

/// The engine clamps numbers to what it supports.
fn applied(patch: &SettingsPatch, settings: &Settings) -> bool {
    patch.connections.is_none_or(|value| value == settings.connections)
        && patch.max_concurrent.is_none_or(|value| value == settings.max_concurrent)
        && patch.max_retries.is_none_or(|value| value == settings.max_retries)
}

fn limit_text(limit: u64) -> String {
    if limit == 0 { "unlimited".into() } else { format::speed(limit) }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn template(options: args::Add) -> AddRequest {
        request_template(&options).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn output_may_contain_a_directory() {
        let cwd = env::current_dir().unwrap();
        let request = template(args::Add { output: Some("sub/a.iso".into()), ..args::Add::default() });
        assert_eq!(request.filename.as_deref(), Some("a.iso"));
        assert_eq!(request.directory, Some(cwd.join("sub")));

        let request = template(args::Add {
            directory: Some("/data".into()),
            output: Some("a.iso".into()),
            ..args::Add::default()
        });
        assert_eq!(request.directory, Some(std::path::absolute("/data").unwrap()));

        let request = template(args::Add { output: Some("a.iso".into()), ..args::Add::default() });
        assert_eq!(request.directory, None);

        let directory = args::Add { output: Some("sub/".into()), ..args::Add::default() };
        assert!(matches!(request_template(&directory), Err(Error::Usage(_))));
    }

    #[test]
    fn credentials_go_to_their_own_fields() {
        let inline = |text: &str| Text::Inline(text.into());
        let request = template(args::Add {
            headers: vec![inline("Cookie: a=1"), inline("X-Token: b: c"), inline("user-agent: UA")],
            ..args::Add::default()
        });
        assert_eq!(request.cookies.as_deref(), Some("a=1"));
        assert_eq!(request.user_agent.as_deref(), Some("UA"));
        assert_eq!(request.headers, [("X-Token".to_owned(), "b: c".to_owned())]);
    }

    #[test]
    fn cookies_are_one_line() {
        let value = |text| cookie_value(text).map_err(|error| error.to_string());
        assert_eq!(value("a=1; b=2\n").unwrap(), "a=1; b=2");
        assert_eq!(value("Cookie: a=1").unwrap(), "a=1");
        assert_eq!(value("é=1").unwrap(), "é=1");
        assert!(value("").is_err());
        assert!(
            value(".example.com\tTRUE\t/\tTRUE\t0\ta\tsecret").is_err_and(|error| !error.contains("secret"))
        );
    }

    #[test]
    fn malformed_headers_are_not_repeated() {
        assert!(split_header("topsecret").is_err_and(|error| !error.to_string().contains("topsecret")));
    }
}
