use std::fmt::Display;

use ldm_ipc::protocol::{Add, Empty, EngineInfo, Info, List, PROTOCOL_VERSION, Remove, RemoveDownload};
use ldm_ipc::types::{AddRequest, DownloadId};
use ldm_ipc::{Client, Error, Paths};
use serde::{Deserialize, Serialize};

use crate::app;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Request {
    Ping,
    Add(Box<Download>),
    /// Takes back a download the browser finished by itself after all.
    Discard {
        id: DownloadId,
    },
    /// Shows the app.
    Open,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Download {
    url: String,
    filename: Option<String>,
    cookies: Option<String>,
    referrer: Option<String>,
    user_agent: Option<String>,
    expected_size: Option<u64>,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Response {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<DownloadId>,
    /// It was in the list before, so nobody may take it back.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    known: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<&'static str>,
    /// Fit for the user.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl Response {
    fn ok() -> Self {
        Self { ok: true, ..Self::default() }
    }

    pub fn error(message: impl Display) -> Self {
        let message = message.to_string().chars().take(500).collect();
        Self { error: Some(message), ..Self::default() }
    }
}

pub fn handle(message: &[u8]) -> Response {
    // The parser's own message may quote the input, which holds cookies.
    let Ok(request) = serde_json::from_slice(message) else {
        return Response::error("the request is malformed");
    };
    let result = match request {
        Request::Ping => {
            connect().map(|_| Response { version: Some(env!("CARGO_PKG_VERSION")), ..Response::ok() })
        }
        Request::Add(download) => add(*download),
        Request::Discard { id } => connect().and_then(|mut client| {
            client
                .call::<RemoveDownload>(Remove { id, delete_file: true })
                .map_err(|error| error.to_string())?;
            Ok(Response::ok())
        }),
        Request::Open => {
            app::open().map(|()| Response::ok()).map_err(|error| format!("cannot open the app: {error}"))
        }
    };
    result.unwrap_or_else(Response::error)
}

fn connect() -> Result<Client, String> {
    let connect = || -> Result<(Client, EngineInfo), Error> {
        let mut client = Client::connect_or_start(&Paths::from_env())?;
        let info = client.call::<Info>(Empty {})?;
        Ok((client, info))
    };
    let (client, info) = connect().map_err(|error| error.to_string())?;
    if info.protocol == PROTOCOL_VERSION {
        Ok(client)
    } else {
        Err("the running download engine has another version; run 'ldm stop' in a terminal".into())
    }
}

fn add(download: Download) -> Result<Response, String> {
    let request = add_request(download)?;
    let mut client = connect()?;
    let before = client.call::<List>(Empty {}).map_err(|error| error.to_string())?;
    let info = client.call::<Add>(request).map_err(|error| error.to_string())?;
    let known = before.iter().any(|other| other.id == info.id);
    Ok(Response { id: Some(info.id), known, ..Response::ok() })
}

fn add_request(download: Download) -> Result<AddRequest, String> {
    let has_scheme = |scheme: &str| {
        download.url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    if has_scheme("magnet:?") {
        return Ok(AddRequest::new(download.url));
    }
    if !has_scheme("http://") && !has_scheme("https://") {
        return Err("only http, https and magnet links can be downloaded".into());
    }
    let text = |value: Option<String>| value.filter(|value| !value.is_empty());
    Ok(AddRequest {
        filename: text(download.filename),
        cookies: text(download.cookies),
        referrer: text(download.referrer),
        user_agent: text(download.user_agent),
        verify: true,
        expected_size: download.expected_size,
        ..AddRequest::new(download.url)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Option<Request> {
        serde_json::from_str(json).ok()
    }

    #[test]
    fn add_carries_everything_the_browser_knows() {
        let Some(Request::Add(download)) = parse(
            r#"{"type":"add","url":"HTTPS://e.com/a","filename":"ä.zip","cookies":"a=1","referrer":"",
                "userAgent":"UA","expectedSize":5}"#,
        ) else {
            panic!("not parsed")
        };
        assert_eq!(
            add_request(*download).unwrap(),
            AddRequest {
                filename: Some("ä.zip".into()),
                cookies: Some("a=1".into()),
                user_agent: Some("UA".into()),
                verify: true,
                expected_size: Some(5),
                ..AddRequest::new("HTTPS://e.com/a")
            }
        );
    }

    #[test]
    fn other_requests() {
        assert!(matches!(parse(r#"{"type":"ping"}"#), Some(Request::Ping)));
        assert!(matches!(parse(r#"{"type":"open"}"#), Some(Request::Open)));
        assert!(matches!(parse(r#"{"type":"discard","id":4}"#), Some(Request::Discard { id: 4 })));
    }

    #[test]
    fn malformed_requests_are_refused_without_repeating_them() {
        for json in [
            "",
            "[]",
            "{}",
            r#"{"type":"run"}"#,
            r#"{"type":"add"}"#,
            r#"{"type":"add","url":"http://e","cookies":["secret"]}"#,
        ] {
            assert_eq!(handle(json.as_bytes()), Response::error("the request is malformed"), "{json}");
        }
    }

    #[test]
    fn magnet_links_carry_nothing_else() {
        let download = Download {
            url: "Magnet:?xt=urn:btih:1".into(),
            cookies: Some("a=1".into()),
            referrer: Some("https://e.com".into()),
            ..Download::default()
        };
        assert_eq!(add_request(download).unwrap(), AddRequest::new("Magnet:?xt=urn:btih:1"));
    }

    #[test]
    fn only_web_links_are_accepted() {
        for url in ["blob:https://e.com/1", "file:///etc/passwd", "data:,x", "http:/", "ä://é", "magnet:"] {
            assert!(add_request(Download { url: url.into(), ..Download::default() }).is_err(), "{url}");
        }
    }
}
