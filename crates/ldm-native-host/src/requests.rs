//! What the extension may ask for. Every request says exactly what it can do, because whoever takes over
//! the extension could send any of them: none changes settings, names a folder or program, or reads logins.

mod add;
mod answer;
mod links;
mod videos;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ldm_ipc::protocol::{
    Empty, EngineInfo, Get, GetMediaTools, Id, Info, InstallMediaTools, List, PROTOCOL_VERSION, Pause,
    Remove, RemoveDownload, Resume,
};
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState};
use ldm_ipc::{Client, Error, Paths};
use serde::Deserialize;
use serde_json::json;

pub use answer::Response;
use answer::{Answer, Problem};

use crate::app;

/// The extension waits 12 s, and Chromium goes on with its own download after 15 s. Answering
/// before that avoids fetching a file twice.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// A site may take its time, and the engine asks a second time with cookies if it refuses.
const INSPECT_TIMEOUT: Duration = Duration::from_secs(75);
const LINKS_TIMEOUT: Duration = Duration::from_secs(60);

/// The browser may finish a download by itself before it hears of the engine, but not much later.
const DISCARD_WITHIN: Duration = Duration::from_secs(120);
/// In the popup, which browsers keep below 600 pixels.
const SHOWN_DOWNLOADS: usize = 3;
/// Above what a system passes on as an argument or a site uses.
const LONGEST_ADDRESS: usize = 16_384;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Request {
    Ping,
    Add(Box<add::File>),
    /// Takes back a download the browser finished by itself after all.
    Discard {
        id: DownloadId,
    },
    /// Shows the app, with an address to look at if there is one.
    Open {
        url: Option<String>,
    },
    /// What is running or waiting.
    Downloads,
    Pause {
        id: DownloadId,
    },
    Resume {
        id: DownloadId,
    },
    Inspect(videos::Page),
    AddVideo(Box<videos::Video>),
    Tools,
    InstallTools,
    /// The links in a text and what they are.
    Links {
        text: String,
    },
    AddLinks(Box<links::Links>),
}

impl Request {
    pub fn parse(message: &[u8]) -> Result<Self, Response> {
        // The parser's own message may quote the input, which holds cookies.
        serde_json::from_slice(message).map_err(|_| Response::error("the request is malformed"))
    }

    pub fn timeout(&self) -> Duration {
        match self {
            Self::Inspect(_) => INSPECT_TIMEOUT,
            Self::AddLinks(_) => LINKS_TIMEOUT,
            _ => TIMEOUT,
        }
    }

    /// Nobody needs the answer once the browser has closed the connection.
    pub fn ends_with_browser(&self) -> bool {
        matches!(self, Self::Inspect(_))
    }

    pub fn answer(self) -> Response {
        let answer = match self {
            Self::Ping => connect().map(|_| Response::with(json!({"version": env!("CARGO_PKG_VERSION")}))),
            Self::Add(file) => file.add(),
            Self::Discard { id } => discard(id),
            Self::Open { url } => open(url),
            Self::Downloads => downloads(),
            Self::Pause { id } => connect().and_then(|mut client| {
                client.call::<Pause>(Id { id })?;
                Ok(Response::default())
            }),
            Self::Resume { id } => connect().and_then(|mut client| {
                client.call::<Resume>(Id { id })?;
                Ok(Response::default())
            }),
            Self::Inspect(page) => page.inspect(),
            Self::AddVideo(video) => video.add(),
            Self::Tools => {
                connect().and_then(|mut client| Ok(videos::tools(&client.call::<GetMediaTools>(Empty {})?)))
            }
            Self::InstallTools => connect()
                .and_then(|mut client| Ok(videos::tools(&client.call::<InstallMediaTools>(Empty {})?))),
            Self::Links { text } => links::read(text),
            Self::AddLinks(links) => links.add(),
        };
        answer.unwrap_or_else(Response::from)
    }
}

fn connect() -> Result<Client, Problem> {
    let connect = || -> Result<(Client, EngineInfo), Error> {
        let mut client = Client::connect_or_start(&Paths::from_env())?;
        let info = client.call::<Info>(Empty {})?;
        Ok((client, info))
    };
    let (client, info) = connect()?;
    if info.protocol == PROTOCOL_VERSION {
        Ok(client)
    } else {
        Err("the running download engine has another version; run 'ldm stop' in a terminal".into())
    }
}

/// Deletes the file as well, so it only takes what has just been added.
fn discard(id: DownloadId) -> Answer {
    let mut client = connect()?;
    let info = client.call::<Get>(Id { id })?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    if now.as_secs().saturating_sub(info.created_at) > DISCARD_WITHIN.as_secs() {
        return Err("this download is too old to be taken back".into());
    }
    client.call::<RemoveDownload>(Remove { id, delete_file: true })?;
    Ok(Response::default())
}

fn open(url: Option<String>) -> Answer {
    let url = url.map(web_address).transpose()?;
    app::open(url.as_deref()).map_err(|error| format!("cannot open the app: {error}"))?;
    Ok(Response::default())
}

fn downloads() -> Answer {
    let mut downloads = connect()?.call::<List>(Empty {})?;
    downloads.retain(|info| is_going_on(info.state));
    downloads.sort_by_key(|info| (!info.state.is_active(), info.id));
    let shown: Vec<_> = downloads.iter().take(SHOWN_DOWNLOADS).map(describe).collect();
    Ok(Response::with(json!({"downloads": shown, "count": downloads.len()})))
}

fn is_going_on(state: DownloadState) -> bool {
    state.is_active() || matches!(state, DownloadState::Queued | DownloadState::Paused)
}

/// Neither address nor folder, which are nobody's business in a browser.
fn describe(info: &DownloadInfo) -> serde_json::Value {
    json!({
        "id": info.id,
        "name": info.filename,
        "summary": info.text.summary,
        "fraction": info.fraction(),
        "canPause": info.state.can_pause(),
        "canResume": info.state.can_resume(),
    })
}

/// Safe to pass on as an argument, too: it cannot be taken for an option or for two.
fn web_address(url: String) -> Result<String, Problem> {
    if !is_plain(&url) || !has_one_of(&url, &["http://", "https://"]) {
        return Err("only http and https addresses are possible here".into());
    }
    Ok(url)
}

/// From which the engine can fetch a file.
fn file_address(url: String) -> Result<String, Problem> {
    if !is_plain(&url) || !has_one_of(&url, &["http://", "https://", "ftp://", "ftps://"]) {
        return Err("only web, FTP and magnet links can be downloaded".into());
    }
    Ok(url)
}

/// Browsers write a quote as %22. On Windows it could end the argument.
fn is_plain(url: &str) -> bool {
    url.len() <= LONGEST_ADDRESS && !url.contains(|c: char| c == '"' || c.is_whitespace() || c.is_control())
}

fn has_one_of(url: &str, schemes: &[&str]) -> bool {
    schemes.iter().any(|scheme| has_scheme(url, scheme))
}

fn has_scheme(url: &str, scheme: &str) -> bool {
    url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme))
}

fn not_empty(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn parse(json: &str) -> Option<Request> {
        serde_json::from_str(json).ok()
    }

    #[test]
    fn plain_requests() {
        assert!(matches!(parse(r#"{"type":"ping"}"#), Some(Request::Ping)));
        assert!(matches!(parse(r#"{"type":"open"}"#), Some(Request::Open { url: None })));
        assert!(matches!(parse(r#"{"type":"discard","id":4}"#), Some(Request::Discard { id: 4 })));
        assert!(matches!(parse(r#"{"type":"pause","id":4}"#), Some(Request::Pause { id: 4 })));
        assert!(matches!(parse(r#"{"type":"install-tools"}"#), Some(Request::InstallTools)));
    }

    #[test]
    fn malformed_requests_are_refused_without_repeating_them() {
        for json in [
            "",
            "[]",
            "{}",
            r#"{"type":"run"}"#,
            r#"{"type":"settings.update","media":{}}"#,
            r#"{"type":"logins.list"}"#,
            r#"{"type":"add"}"#,
            r#"{"type":"add","url":"http://e","cookies":["secret"]}"#,
            r#"{"type":"inspect","url":"http://e","cookies":"secret"}"#,
            r#"{"type":"add-video","url":"http://e","format":"secret"}"#,
        ] {
            let refused = Request::parse(json.as_bytes()).err();
            assert_eq!(refused, Some(Response::error("the request is malformed")), "{json}");
        }
    }

    #[test]
    fn only_slow_requests_take_longer_than_the_browser_waits() {
        let timeout = |json: &str| parse(json).unwrap().timeout();
        assert_eq!(timeout(r#"{"type":"add","url":"http://e"}"#), TIMEOUT);
        assert_eq!(timeout(r#"{"type":"add-video","url":"http://e","format":"best"}"#), TIMEOUT);
        assert!(timeout(r#"{"type":"inspect","url":"http://e"}"#) > Duration::from_secs(60));
    }

    #[test]
    fn addresses_that_an_app_could_misunderstand_are_refused() {
        for url in
            ["", "--help", "file:///etc/passwd", "magnet:?xt=1", "https://e.com/a b", "https://e.com/\"--x"]
        {
            assert!(web_address(url.into()).is_err(), "{url}");
        }
        assert!(web_address(format!("https://e.com/{}", "a".repeat(LONGEST_ADDRESS))).is_err());
        assert_eq!(web_address("HTTPS://e.com/ü?a=1".into()).unwrap(), "HTTPS://e.com/ü?a=1");
        // The app shows pages, but the engine also knows other servers.
        assert!(web_address("ftp://e.com/a".into()).is_err());
        assert_eq!(file_address("ftp://e.com/a".into()).unwrap(), "ftp://e.com/a");
        assert!(file_address("file:///etc/passwd".into()).is_err());
    }

    #[test]
    fn the_browser_learns_neither_address_nor_folder() {
        let info = DownloadInfo {
            id: 7,
            url: "https://e.com/secret".into(),
            directory: "/home/me".into(),
            filename: "a.zip".into(),
            total: Some(4),
            downloaded: 1,
            ..DownloadInfo::default()
        };
        assert_eq!(
            describe(&info),
            json!({"id": 7, "name": "a.zip", "summary": "", "fraction": 0.25, "canPause": true, "canResume": false})
        );
    }
}
