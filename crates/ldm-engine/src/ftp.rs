//! FTP (RFC 959, 2228, 2428 and 3659), only for fetching. Its answers are told in the terms of HTTP, so
//! that the rest of the engine need not know the difference: ranges, validators, statuses. A folder
//! becomes a web page with its files.

mod control;
mod listing;
mod session;
mod sessions;

use std::collections::HashSet;
use std::fmt::Write;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use tokio::io::AsyncReadExt;
use url::{Host, Url};

use crate::filename::percent_decode_bytes;
use crate::links;
use crate::net::{BoxedStream, Family, Network, Target, io_text, permanent, transient};
use crate::transport::{Body, BoxFuture, Credentials, MESSAGE, Request, Response, TransportError};
use control::Reply;
use session::{Encryption, Facts, Failure, Found, Place, Session};
use sessions::Sessions;

const READ_BUFFER: usize = 64 * 1024;
const MIN_READ: usize = 8 * 1024;
const MAX_LISTING: usize = 8 * 1024 * 1024;
/// For the word that a file is complete, after all of it has arrived.
const LAST_WORD: Duration = Duration::from_secs(15);

#[derive(Default)]
pub(crate) struct Ftp {
    network: Arc<Network>,
    sessions: Arc<Sessions>,
    /// Logins that have worked. If one of them is refused, there are too many connections.
    proven: Mutex<HashSet<Place>>,
}

pub(crate) struct FtpError {
    pub error: TransportError,
    /// A proxy does not let us through, but may fetch the file itself.
    pub is_for_proxy: bool,
}

impl From<TransportError> for FtpError {
    fn from(error: TransportError) -> Self {
        Self { error, is_for_proxy: false }
    }
}

/// What of a file is wanted, from the headers of the request.
struct Wish {
    range: Option<(u64, Option<u64>)>,
    if_range: Option<String>,
}

impl Wish {
    fn of(request: &Request) -> Self {
        let header = |wanted: &str| {
            let is_it = |(name, _): &&(String, String)| name.eq_ignore_ascii_case(wanted);
            request.headers.iter().find(is_it).map(|(_, value)| value.as_str())
        };
        let range = header("range").and_then(|range| {
            let (start, last) = range.strip_prefix("bytes=")?.split_once('-')?;
            let last = if last.is_empty() { None } else { Some(last.parse::<u64>().ok()?.checked_add(1)?) };
            Some((start.parse().ok()?, last))
        });
        Self { range, if_range: header("if-range").map(str::to_owned) }
    }
}

/// The path of an address.
struct Path {
    /// As the server gets it, relative to the folder in which a login begins.
    name: Vec<u8>,
    is_folder: bool,
}

impl Path {
    fn of(url: &Url) -> Self {
        // RFC 1738 lets an address ask for text or a list this way.
        let path = match url.path().rsplit_once(";type=") {
            Some((path, kind)) if kind.len() == 1 => path,
            _ => url.path(),
        };
        let path = path.strip_prefix('/').unwrap_or(path);
        let name = path.strip_suffix('/').unwrap_or(path);
        Self { name: percent_decode_bytes(name), is_folder: name.len() < path.len() || name.is_empty() }
    }

    /// All that the address may stand for. Some take the path from the top folder, and old servers do not
    /// know UTF-8.
    fn readings(&self, begins_at_top: bool, knows_utf8: bool) -> Vec<Vec<u8>> {
        let mut readings = vec![self.name.clone()];
        if !knows_utf8
            && let Ok(name) = std::str::from_utf8(&self.name)
            && !name.is_ascii()
            && let Some(latin) = name.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect()
        {
            readings.push(latin);
        }
        if !begins_at_top && !self.name.starts_with(b"/") {
            let from_top: Vec<_> = readings.iter().map(|name| [b"/", &name[..]].concat()).collect();
            readings.extend(from_top);
        }
        readings
    }
}

impl Ftp {
    pub fn new(network: Arc<Network>) -> Self {
        Self { network, ..Self::default() }
    }

    pub async fn fetch(&self, request: &Request) -> Result<Response, FtpError> {
        let route = &request.route;
        let (url, is_ftps) = links::read(&request.url).ok_or_else(|| permanent("invalid URL"))?;
        let host = match url.host() {
            Some(Host::Ipv6(address)) => address.to_string(),
            Some(host) => host.to_string(),
            None => return Err(permanent("the URL has no host").into()),
        };
        let saved = route.credentials.as_deref();
        let is_withheld = saved.is_some_and(|saved| !saved.may_be_sent(is_ftps));
        let (username, password) = login(&url, saved.filter(|_| !is_withheld));
        // The usual port for connections that turn to encryption, and then the one for those that begin
        // with it, which other programs take `ftps` for.
        let ways = match (is_ftps, url.port()) {
            (false, port) => vec![(port.unwrap_or(21), Encryption::None)],
            (true, Some(990)) => vec![(990, Encryption::Implicit)],
            (true, Some(port)) => vec![(port, Encryption::Explicit)],
            (true, None) => vec![(21, Encryption::Explicit), (990, Encryption::Implicit)],
        };
        let places: Vec<Place> = ways
            .into_iter()
            .map(|(port, encryption)| Place {
                host: host.clone(),
                port,
                encryption,
                username: username.clone(),
                password: password.clone(),
            })
            .collect();
        let (path, wish) = (Path::of(&url), Wish::of(request));
        let generation = self.network.generation();
        for place in &places {
            while let Some(session) = self.sessions.take(place, route, generation).await {
                match self.ask(session, &request.url, &path, &wish).await {
                    // An idle session may end at any moment.
                    Err(Failure::Lost(_)) => {}
                    answer => return Ok(self.settle(answer, &request.url)?),
                }
            }
        }
        let mut answer = Err(Failure::Lost(transient("no answer")));
        for (index, place) in places.iter().enumerate() {
            let is_proven = self.proven.lock().unwrap().contains(place);
            match Session::open(&self.network, place, route, generation, is_proven).await {
                Ok(session) => {
                    self.proven.lock().unwrap().insert(place.clone());
                    if let Some(saved) = saved {
                        saved.is_sent(is_ftps);
                    }
                    answer = self.ask(session, &request.url, &path, &wish).await;
                    break;
                }
                Err(Failure::Login(_)) if is_withheld => {
                    let message = "the saved password is only sent over a secure connection";
                    answer = Err(Failure::Login(message.to_owned()));
                    break;
                }
                Err(failure @ (Failure::Busy(_) | Failure::Login(_))) => {
                    answer = Err(failure);
                    break;
                }
                // The first reason is the one that counts.
                Err(failure) if index == 0 => answer = Err(failure),
                Err(_) => {}
            }
        }
        let target = Target { family: Family::Ftp, host: &host, port: places[0].port };
        let is_blocked = matches!(&answer, Err(Failure::Lost(error)) if !error.transient);
        self.settle(answer, &request.url).map_err(|error| FtpError {
            error,
            is_for_proxy: is_blocked && !is_ftps && !route.public_only && self.network.could_forward(target),
        })
    }

    async fn ask(
        &self,
        mut session: Session,
        address: &str,
        path: &Path,
        wish: &Wish,
    ) -> Result<Response, Failure> {
        if path.is_folder {
            return self.list(session, address, path).await;
        }
        let knows_utf8 = path.name.is_ascii() || session.knows_utf8().await?;
        // Most names are right at once, so nobody asks where the login has led to before.
        let mut readings = path.readings(true, knows_utf8);
        let mut found = session.find(&readings).await?;
        if !matches!(found, Found::File(..)) && !session.begins_at_top().await? {
            readings = path.readings(false, knows_utf8);
            if let Found::Nothing = found {
                found = session.find(&readings).await?;
            }
        }
        let facts = match found {
            Found::File(index, facts) => {
                return self.retrieve(session, address, &readings[index], facts, wish).await;
            }
            Found::Nothing | Found::Unknown => Facts::default(),
        };
        // Only the attempt shows which name is right.
        let mut refusal = None;
        for name in &readings {
            match self.retrieve(session, address, name, facts.clone(), wish).await {
                Err(Failure::Missing(failed, reply)) => {
                    session = *failed;
                    refusal.get_or_insert(reply);
                }
                answer => return answer,
            }
        }
        for name in &readings {
            // As web servers do it when the slash is missing.
            if session.control.ask("CWD", name).await?.is_positive() {
                return self.list_here(session, &format!("{address}/")).await;
            }
        }
        let reply = refusal.unwrap_or_else(|| Reply::missing("Not found"));
        Err(Failure::Missing(Box::new(session), reply))
    }

    async fn retrieve(
        &self,
        mut session: Session,
        address: &str,
        name: &[u8],
        facts: Facts,
        wish: &Wish,
    ) -> Result<Response, Failure> {
        let is_same = wish.if_range.is_none() || wish.if_range == facts.modified;
        let wanted = wish.range.filter(|_| is_same).zip(facts.size);
        let wanted = wanted.map(|((start, end), size)| (start, end.unwrap_or(size).min(size), size));
        if let Some((start, _, size)) = wanted
            && start >= size
            && size > 0
        {
            self.sessions.put(session);
            return Ok(answer(
                416,
                address,
                vec![("content-range", format!("bytes */{size}"))],
                Bytes::new(),
            ));
        }
        let data = session.open_data(&self.network).await?;
        let mut part = None;
        if let Some((start, end, _)) = wanted.filter(|(start, end, _)| start < end) {
            let reply = session.control.ask("REST", start.to_string().as_bytes()).await?;
            match reply.code {
                300..400 => part = Some((start, end)),
                421 => return Err(Failure::busy(&reply)),
                // The whole file is the only other choice.
                _ => {}
            }
        }
        let reply = session.control.ask("RETR", name).await?;
        match reply.code {
            100..200 => {}
            400..500 => return Err(Failure::busy(&reply)),
            _ => return Err(Failure::Missing(Box::new(session), reply)),
        }
        let data = session.encrypt_data(&self.network, data).await?;
        let size = facts.size.or_else(|| announced_size(&reply));
        let mut headers = vec![("content-disposition", disposition(name))];
        headers.extend(facts.modified.map(|modified| ("last-modified", modified)));
        let (status, length) = match (part, size) {
            (Some((start, end)), Some(size)) => {
                headers.push(("content-range", format!("bytes {start}-{}/{size}", end - 1)));
                headers.push(("accept-ranges", "bytes".to_owned()));
                (206, Some(end - start))
            }
            (_, size) => (200, size),
        };
        headers.extend(length.map(|length| ("content-length", length.to_string())));
        let from = session.way.address();
        let body = FileBody {
            data: Some(data),
            left: length,
            goes_to_end: part.is_none_or(|(_, end)| Some(end) == size),
            buffer: BytesMut::new(),
            session: Some(session),
            sessions: self.sessions.clone(),
        };
        let response = answer(status, address, headers, Bytes::new());
        Ok(Response { body: Box::new(body), address: from, ..response })
    }

    async fn list(&self, mut session: Session, address: &str, path: &Path) -> Result<Response, Failure> {
        if path.name.is_empty() {
            return self.list_here(session, address).await;
        }
        let knows_utf8 = session.knows_utf8().await?;
        let begins_at_top = session.begins_at_top().await?;
        let mut refusal = None;
        for name in path.readings(begins_at_top, knows_utf8) {
            let reply = session.control.ask("CWD", &name).await?;
            match reply.code {
                200..300 => return self.list_here(session, address).await,
                421 => return Err(Failure::busy(&reply)),
                _ => refusal.get_or_insert(reply),
            };
        }
        let reply = refusal.unwrap_or_else(|| Reply::missing("Not found"));
        Err(Failure::Missing(Box::new(session), reply))
    }

    /// The session is of no use for files after that, because it has gone to another folder.
    async fn list_here(&self, mut session: Session, address: &str) -> Result<Response, Failure> {
        for (command, is_exact) in [("MLSD", true), ("LIST", false)] {
            let data = session.open_data(&self.network).await?;
            let reply = session.control.ask(command, b"").await?;
            match reply.code {
                100..200 => {}
                _ if is_exact && reply.is_unknown() => continue,
                400..500 => return Err(Failure::busy(&reply)),
                _ => return Err(Failure::Lost(permanent(reply.describe()))),
            }
            let mut data = session.encrypt_data(&self.network, data).await?;
            let (mut listing, mut buffer) = (Vec::new(), vec![0; READ_BUFFER]);
            while listing.len() < MAX_LISTING {
                match data.read(&mut buffer).await {
                    Ok(0) => break,
                    Ok(length) => listing.extend_from_slice(&buffer[..length]),
                    Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => break,
                    Err(error) => return Err(error.into()),
                }
            }
            let folder = links::read(address).map(|(url, _)| text(&percent_decode_bytes(url.path())));
            let page = listing::page(&folder.unwrap_or_default(), &listing::parse(&listing, is_exact));
            let headers = vec![
                ("content-type", "text/html; charset=utf-8".to_owned()),
                ("content-length", page.len().to_string()),
            ];
            let response = answer(200, address, headers, page.into());
            return Ok(Response { address: session.way.address(), ..response });
        }
        Err(Failure::Lost(permanent("the server does not list its files")))
    }

    /// What the server refuses becomes an answer with a status, as from a web server.
    fn settle(&self, answer: Result<Response, Failure>, address: &str) -> Result<Response, TransportError> {
        let (status, message) = match answer {
            Ok(response) => return Ok(response),
            Err(Failure::Lost(error)) => return Err(error),
            Err(Failure::Busy(message)) => (503, message),
            Err(Failure::Login(message)) => (401, message),
            Err(Failure::Missing(session, reply)) => {
                self.sessions.put(*session);
                let text = reply.lines.concat().to_ascii_lowercase();
                let is_forbidden =
                    ["denied", "permission", "not allowed"].iter().any(|word| text.contains(word));
                let status = match reply.code {
                    550 | 553 if is_forbidden => 403,
                    550 | 553 => 404,
                    _ => 501,
                };
                (status, reply.describe())
            }
        };
        Ok(self::answer(status, address, vec![(MESSAGE, message)], Bytes::new()))
    }
}

/// A login in the address wins. If that is only a name, the saved password for this name counts.
fn login(url: &Url, saved: Option<&Credentials>) -> (Vec<u8>, Vec<u8>) {
    let username = percent_decode_bytes(url.username());
    let saved = saved.filter(|saved| {
        url.password().is_none() && (username.is_empty() || username == saved.username.as_bytes())
    });
    match saved {
        Some(saved) => (saved.username.clone().into(), saved.password.clone().into()),
        None if username.is_empty() => (session::ANONYMOUS.into(), b"anonymous@".to_vec()),
        None => (username, percent_decode_bytes(url.password().unwrap_or_default())),
    }
}

fn answer(status: u16, address: &str, headers: Vec<(&str, String)>, content: Bytes) -> Response {
    Response {
        status,
        url: address.to_owned(),
        headers: headers.into_iter().map(|(name, value)| (name.to_owned(), value)).collect(),
        body: Box::new(Content(Some(content).filter(|content| !content.is_empty()))),
        redirects: Vec::new(),
        address: None,
    }
}

/// Servers without `SIZE` often tell the length anyway: "150 Opening data connection for a (1234 bytes)".
fn announced_size(reply: &Reply) -> Option<u64> {
    let text = reply.text().to_ascii_lowercase();
    let (before, _) = text.rsplit_once(" bytes")?;
    before.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// The name in the encoding of the server, which the end of an address does not tell.
fn disposition(name: &[u8]) -> String {
    let name = name.rsplit(|&byte| byte == b'/').next().unwrap_or(name);
    format!("attachment; filename*=UTF-8''{}", percent_encode(text(name).as_bytes()))
}

/// UTF-8, or else what old servers have most likely meant.
fn text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(),
    }
}

fn percent_encode(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len());
    for &byte in bytes {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => encoded.push(byte.into()),
            _ => {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

struct Content(Option<Bytes>);

impl Body for Content {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async { Ok(self.0.take()) })
    }
}

struct FileBody {
    data: Option<BoxedStream>,
    /// `None` if nobody knows.
    left: Option<u64>,
    goes_to_end: bool,
    buffer: BytesMut,
    session: Option<Session>,
    sessions: Arc<Sessions>,
}

impl FileBody {
    /// Nobody needs more of the file, so the session is free for another one.
    fn release(&mut self) {
        let data = self.data.take();
        if let Some(session) = self.session.take() {
            let is_complete = self.goes_to_end && self.left == Some(0);
            self.sessions.settle(session, data.filter(|_| is_complete));
        }
    }

    /// The server sends no more.
    async fn end(&mut self) -> Result<(), TransportError> {
        self.data = None;
        let Some(mut session) = self.session.take() else { return Ok(()) };
        let is_open_end = self.left.is_none();
        match session.control.reply_within(LAST_WORD).await {
            Ok(reply) => {
                if reply.code != 421 {
                    // Only the file has ended early, and the login still holds.
                    self.sessions.put(session);
                }
                match reply.is_positive() {
                    true if is_open_end => Ok(()),
                    true => Err(transient("the connection was closed early")),
                    false => Err(transient(reply.describe())),
                }
            }
            // Routers forget the connection for commands while a large file takes its time.
            Err(error) if error.kind() == io::ErrorKind::TimedOut && is_open_end => Ok(()),
            Err(error) if is_open_end => Err(transient(format!("connection lost: {}", io_text(&error)))),
            Err(_) => Err(transient("the connection was closed early")),
        }
    }
}

impl Body for FileBody {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async move {
            if self.left == Some(0) {
                self.release();
            }
            let Some(data) = &mut self.data else { return Ok(None) };
            if self.buffer.capacity() < MIN_READ {
                self.buffer.reserve(READ_BUFFER);
            }
            match data.read_buf(&mut self.buffer).await {
                Ok(0) => self.end().await.map(|()| None),
                // Many servers end encrypted connections without saying so. The last word tells more.
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => self.end().await.map(|()| None),
                Err(error) => Err(transient(format!("connection lost: {}", io_text(&error)))),
                Ok(_) => {
                    let mut chunk = self.buffer.split();
                    if let Some(left) = &mut self.left {
                        chunk.truncate(usize::try_from(*left).unwrap_or(usize::MAX));
                        *left -= chunk.len() as u64;
                    }
                    Ok(Some(chunk.freeze()))
                }
            }
        })
    }
}

impl Drop for FileBody {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(address: &str) -> (String, bool) {
        let path = Path::of(&links::read(address).unwrap().0);
        (text(&path.name), path.is_folder)
    }

    #[test]
    fn paths() {
        assert_eq!(path("ftp://a/b/c%20d.zip"), ("b/c d.zip".to_owned(), false));
        assert_eq!(path("ftp://a/%2Fetc/motd;type=i"), ("/etc/motd".to_owned(), false));
        assert_eq!(path("ftp://a/pub/"), ("pub".to_owned(), true));
        assert_eq!(path("ftp://a"), (String::new(), true));
        assert_eq!(path("ftps://a/caf%E9"), ("café".to_owned(), false));
        let old = Path { name: "ü".into(), is_folder: false };
        assert_eq!(old.readings(true, true), ["ü".as_bytes()]);
        assert_eq!(old.readings(false, false), ["ü".as_bytes(), b"\xfc", "/ü".as_bytes(), b"/\xfc"]);
    }

    #[test]
    fn logins() {
        let of = |address: &str, saved: Option<(&str, &str)>| {
            let saved = saved.map(|(name, password)| Credentials::new(name.into(), password.into()));
            let (name, password) = login(&links::read(address).unwrap().0, saved.as_ref());
            format!("{}:{}", text(&name), text(&password))
        };
        assert_eq!(of("ftp://a/", None), "anonymous:anonymous@");
        assert_eq!(of("ftp://a/", Some(("me", "x"))), "me:x");
        assert_eq!(of("ftp://me@a/", Some(("me", "x"))), "me:x");
        assert_eq!(of("ftp://you@a/", Some(("me", "x"))), "you:");
        assert_eq!(of("ftp://me:%3A@a/", Some(("me", "x"))), "me::");
    }

    #[test]
    fn sizes_that_come_late() {
        let size = |text: &str| announced_size(&Reply { code: 150, lines: vec![text.to_owned()] });
        assert_eq!(size("Opening BINARY mode data connection for a 5.zip (1234 bytes)."), Some(1234));
        assert_eq!(size("1234 bytes to download"), Some(1234));
        assert_eq!(size("打开数据连接（7 bytes)"), Some(7));
        assert_eq!(size("File status okay"), None);
        assert_eq!(size("(many bytes)"), None);
    }

    #[test]
    fn names_for_the_disk() {
        let name =
            |bytes: &[u8]| crate::filename::from_response(Some(&disposition(bytes)), "ftp://a/x", None);
        assert_eq!(name(b"pub/caf\xe9.txt"), "café.txt");
        assert_eq!(name("pub/日本 1.txt".as_bytes()), "日本 1.txt");
        assert_eq!(name(b"a;b\"c.txt"), "a;b_c.txt");
    }
}
