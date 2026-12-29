//! Addresses: finding them, replacing them, and the logins for them.

use std::io::{self, Read};
use std::sync::Arc;
use std::time::Duration;

use flate2::read::{DeflateDecoder, MultiGzDecoder, ZlibDecoder};
use ldm_types::{Cookie, Link, Login, PageLinks};
use tokio::time::timeout;

use super::{Engine, Inner, now, run_blocking};
use crate::error::Error;
use crate::logins::SavedLogin;
use crate::source::{announced_length, status_error};
use crate::transport::{Response, TransportError};
use crate::{Result, links};

const PAGE_TIMEOUT: Duration = Duration::from_secs(45);
/// Enough for thousands of links. What comes after that is left out.
const MAX_PAGE: usize = 16 * 1024 * 1024;
/// Sites may tell a browser from a program by it, and send the latter an empty page.
const PAGE_TYPES: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8";

impl Engine {
    /// Finds the links in a text and expands patterns. Asks nobody. Fails if a pattern would make too much of a
    /// long link.
    pub fn read_links(&self, text: &str) -> Result<Vec<Link>> {
        let categories = self.inner.lock().settings.categories.clone();
        links::find(text, &categories).map_err(Error::Invalid)
    }

    /// Everything that a web page leads to. `cookies` are used only if the site refuses without them.
    pub async fn page_links(&self, url: &str, cookies: Vec<Cookie>) -> Result<PageLinks> {
        let url = links::parse(url)?;
        // Spawned because timeouts need a Tokio context, and ended together with this future.
        let inner = self.inner.clone();
        let reading = async move { timeout(PAGE_TIMEOUT, inner.read_page(url, &cookies)).await };
        let mut reading = super::torrents::Ending(self.inner.runtime.spawn(reading));
        match (&mut reading.0).await {
            Ok(Ok(page)) => page,
            Ok(Err(_)) => Err(Error::Rejected("the server does not respond".into())),
            Err(_) => Err(Error::Rejected("internal error".into())),
        }
    }

    pub fn logins(&self) -> Vec<Login> {
        self.inner.logins.list()
    }

    /// Replaces the one that is there for this host.
    pub async fn set_login(&self, host: &str, username: String, password: String) -> Result<Vec<Login>> {
        let host = links::login_host(host);
        let host = host.ok_or_else(|| Error::Invalid("this is not the name of a server".into()))?;
        let is_line = |text: &str| !text.chars().any(char::is_control);
        if username.is_empty() || !is_line(&username) || !is_line(&password) {
            return Err(Error::Invalid("enter a name and a password".into()));
        }
        self.inner.logins.set(SavedLogin { host, username, password, was_encrypted: false });
        self.inner.save_logins().await?;
        Ok(self.logins())
    }

    pub async fn remove_login(&self, host: &str) -> Result<Vec<Login>> {
        self.inner.logins.remove(&links::login_host(host).unwrap_or_else(|| host.to_owned()));
        self.inner.save_logins().await?;
        Ok(self.logins())
    }
}

impl Inner {
    pub(super) async fn save_logins(self: &Arc<Self>) -> Result<()> {
        let inner = self.clone();
        run_blocking(&self.runtime, move || inner.save_logins_now()).await
    }

    pub(super) fn save_logins_now(&self) -> io::Result<()> {
        self.logins.save(&self.store.read().unwrap())
    }

    async fn read_page(self: Arc<Self>, url: String, cookies: &[Cookie]) -> Result<PageLinks> {
        let rejected = |error: TransportError| Error::Rejected(error.message);
        let mut response = self.ask_for_page(&url, None).await.map_err(rejected)?;
        // The page that refuses may be another one than the page that was asked for.
        for address in [url, response.url.clone()] {
            if !matches!(response.status, 401 | 403) {
                break;
            }
            if let Some(cookies) = cookies_for(&address, cookies) {
                response = self.ask_for_page(&address, Some(cookies)).await.map_err(rejected)?;
            }
        }
        if !matches!(response.status, 200 | 203 | 206) {
            return Err(rejected(status_error(&response).0));
        }
        announced_length(&response).map_err(rejected)?;
        let encoding = response.header("content-encoding").unwrap_or("identity").trim().to_ascii_lowercase();
        let kind = response.header("content-type").map(str::to_owned);
        let (address, content) = (response.url.clone(), read_start(response).await.map_err(rejected)?);
        let categories = self.lock().settings.categories.clone();
        let reading = self.runtime.spawn_blocking(move || {
            let content = match unpacked(content, &encoding) {
                Some(content) => content,
                None => {
                    let message = "the server only sends the page compressed in a way that is unknown here";
                    return Err(message.to_owned());
                }
            };
            let name = kind.as_deref().unwrap_or_default().to_ascii_lowercase();
            let is = |what: &str| name.contains(what);
            // Without a type, or with a wrong one, only the content tells.
            if is("html") || is("xml") || links::looks_like_page(&content) {
                let page = links::read_page(&content, kind.as_deref(), &address, &categories);
                return Ok(PageLinks { title: page.title, links: page.links });
            }
            match std::str::from_utf8(&content).ok().filter(|_| is("text/plain")) {
                Some(text) => {
                    links::find(text, &categories).map(|links| PageLinks { title: String::new(), links })
                }
                None => Err("there is a file at this address, and not a web page".to_owned()),
            }
        });
        let page = reading.await.map_err(|_| Error::Rejected("internal error".into()))?;
        page.map_err(Error::Rejected)
    }

    async fn ask_for_page(&self, url: &str, cookies: Option<String>) -> Result<Response, TransportError> {
        let mut headers = vec![("Accept".to_owned(), PAGE_TYPES.to_owned())];
        headers.extend(cookies.map(|cookies| ("Cookie".to_owned(), cookies)));
        self.source(url.to_owned(), headers).get(None, None).await
    }
}

/// As much of it as anybody needs.
async fn read_start(mut response: Response) -> Result<Vec<u8>, TransportError> {
    let mut content = Vec::new();
    while let Some(chunk) = response.body.chunk().await? {
        content.extend_from_slice(&chunk);
        if content.len() >= MAX_PAGE {
            break;
        }
    }
    Ok(content)
}

/// Some servers compress although nobody has asked for that. Never more than `MAX_PAGE`, whatever it
/// unpacks to, and as much as there is if the rest was cut off. `None` for an encoding that is unknown.
fn unpacked(content: Vec<u8>, encoding: &str) -> Option<Vec<u8>> {
    let read = |reader: &mut dyn Read| {
        let mut plain = Vec::new();
        let _ = reader.take(MAX_PAGE as u64).read_to_end(&mut plain);
        plain
    };
    match encoding {
        "" | "identity" => Some(content),
        "gzip" | "x-gzip" => Some(read(&mut MultiGzDecoder::new(&content[..]))),
        // With the frame of zlib, as the standard says, or without, as some servers do it.
        "deflate" => Some(match read(&mut ZlibDecoder::new(&content[..])) {
            plain if plain.is_empty() => read(&mut DeflateDecoder::new(&content[..])),
            plain => plain,
        }),
        _ => None,
    }
}

/// Those that a browser would send to this address, as the value of the header.
fn cookies_for(address: &str, cookies: &[Cookie]) -> Option<String> {
    let (url, _) = links::read(address).filter(|(url, _)| url.scheme().starts_with("http"))?;
    let host = url.host_str()?;
    let is_right = |cookie: &&Cookie| {
        let domain = cookie.domain.trim().to_ascii_lowercase();
        let is_for_host = match domain.strip_prefix('.') {
            // An address of a server has no names below it.
            Some(domain) => {
                host == domain
                    || host.parse::<std::net::IpAddr>().is_err()
                        && host
                            .strip_suffix(domain)
                            .is_some_and(|rest| !domain.is_empty() && rest.ends_with('.'))
            }
            None => host == domain,
        };
        let path = if cookie.path.starts_with('/') { cookie.path.as_str() } else { "/" };
        let is_for_path = url
            .path()
            .strip_prefix(path)
            .is_some_and(|rest| path.ends_with('/') || rest.is_empty() || rest.starts_with('/'));
        let is_valid = |text: &str| !text.contains([';', '\r', '\n', '\0']);
        is_for_host
            && is_for_path
            && (!cookie.secure || url.scheme() == "https")
            && cookie.expires.is_none_or(|expires| expires > now())
            && !cookie.name.is_empty()
            && is_valid(&cookie.name)
            && is_valid(&cookie.value)
    };
    let pairs: Vec<String> =
        cookies.iter().filter(is_right).map(|cookie| format!("{}={}", cookie.name, cookie.value)).collect();
    (!pairs.is_empty()).then(|| pairs.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(domain: &str, path: &str, name: &str) -> Cookie {
        Cookie {
            domain: domain.into(),
            path: path.into(),
            name: name.into(),
            value: "1".into(),
            ..Cookie::default()
        }
    }

    #[test]
    fn cookies_go_where_they_belong() {
        let cookies = [
            cookie("a.example", "/", "host"),
            cookie(".a.example", "/", "below"),
            cookie("a.example", "/dir", "dir"),
            Cookie { secure: true, ..cookie("a.example", "/", "secure") },
            Cookie { expires: Some(5), ..cookie("a.example", "/", "old") },
            cookie("b.example", "/", "other"),
            cookie(".", "/", "none"),
            Cookie { value: "x\r\nEvil: 1".into(), ..cookie("a.example", "/", "evil") },
        ];
        let of = |address: &str| cookies_for(address, &cookies);
        assert_eq!(of("https://a.example/dir/x").as_deref(), Some("host=1; below=1; dir=1; secure=1"));
        assert_eq!(of("http://a.example/directory").as_deref(), Some("host=1; below=1"));
        assert_eq!(of("http://www.a.example/dir").as_deref(), Some("below=1"));
        assert_eq!(of("http://evila.example/"), None);
        assert_eq!(of("http://a.example.evil/"), None);
        assert_eq!(of("ftp://a.example/"), None);
    }
}
