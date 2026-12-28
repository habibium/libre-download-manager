//! Built-in [`Transport`]: HTTP/1.1 over TCP and rustls.
//!
//! Deliberately without HTTP/2, which would multiplex all segments of a
//! download onto one connection.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{
    AUTHORIZATION, HOST, HeaderMap, HeaderName, HeaderValue, LOCATION, PROXY_AUTHENTICATE,
    PROXY_AUTHORIZATION, REFERER, WWW_AUTHENTICATE,
};
use hyper_util::rt::TokioIo;
use ldm_types::ProxySettings;
use tokio::task::AbortHandle;
use tokio::time::timeout;
use url::{Host, Position, Url};

use crate::filename::percent_decode;
use crate::ftp::Ftp;
use crate::links;
use crate::net::{
    BoxedStream, Challenge, Family, Network, PROXY_ATTEMPTS, Proxy, Target, best_challenge, io_text,
    is_public, permanent, transient,
};
use crate::transport::{
    Body, BoxFuture, Credentials, MESSAGE, Redirect, Request, Response, Route, Transport, TransportError,
};

const MAX_REDIRECTS: usize = 20;
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// Hyper's default grows to 400 kB for every connection.
const READ_BUFFER: usize = 64 * 1024;
/// What comes with a refusal is read, as long as it is short, so that the connection can be used again.
const MAX_REFUSAL: usize = 64 * 1024;
const REFUSAL_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CHALLENGES: usize = 64;

/// All that may follow a redirect to another origin. Anything else could be a
/// credential, including headers the user added.
const SAFE_HEADERS: [&str; 7] =
    ["accept", "accept-encoding", "accept-language", "if-range", "range", "referer", "user-agent"];

pub(crate) fn is_safe_header(name: &str) -> bool {
    SAFE_HEADERS.iter().any(|safe| safe.eq_ignore_ascii_case(name))
}

/// Leaves in the headers what `target` may hear about the page, see [`links::referrer_for`].
pub(crate) fn trim_referrer(headers: &mut Vec<(String, String)>, target: &str) {
    headers.retain_mut(|(name, value)| {
        if !name.eq_ignore_ascii_case("referer") {
            return true;
        }
        match links::referrer_for(value, target) {
            Some(referrer) => {
                *value = referrer;
                true
            }
            None => false,
        }
    });
}

pub(crate) fn has_credentials(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| !url.username().is_empty() || url.password().is_some())
}

/// Whether credentials for one address may be sent to the other.
pub(crate) fn is_same_origin(from: &str, to: &str) -> bool {
    Url::parse(from).ok().zip(Url::parse(to).ok()).is_some_and(|(from, to)| may_share_credentials(&from, &to))
}

/// HTTP and FTP, directly or through a proxy.
#[derive(Default)]
pub struct HttpTransport {
    network: Arc<Network>,
    pool: Arc<Pool>,
    ftp: Ftp,
    /// How servers and proxies want to be told the name and password, to do it at once the next time.
    challenges: Mutex<HashMap<String, Arc<Challenge>>>,
}

impl HttpTransport {
    pub fn new() -> Self {
        Self::on(Network::default())
    }

    /// With fixed addresses for some host names, as in `/etc/hosts`.
    pub fn with_hosts(hosts: HashMap<String, Vec<SocketAddr>>) -> Self {
        Self::on(Network::with_hosts(hosts))
    }

    fn on(network: Network) -> Self {
        let network = Arc::new(network);
        Self { ftp: Ftp::new(network.clone()), network, ..Self::default() }
    }

    async fn fetch(&self, request: Request) -> Result<Response, TransportError> {
        if crate::links::read(&request.url).is_some_and(|(url, _)| url.scheme() == "ftp") {
            return match self.ftp.fetch(&request).await {
                // Such proxies often only talk to FTP servers themselves.
                Err(error) if error.is_for_proxy => {
                    self.fetch_over_http(request).await.map_err(|_| error.error)
                }
                other => other.map_err(|error| error.error),
            };
        }
        self.fetch_over_http(request).await
    }

    async fn fetch_over_http(&self, request: Request) -> Result<Response, TransportError> {
        let mut url = parse_url(&request.url)?;
        let mut headers = header_map(&request.headers)?;
        let mut route = request.route;
        // As for FTP, a name alone in the address stands for the saved password of this name.
        let name = percent_decode(url.username());
        let saved = route.credentials.take();
        let saved =
            saved.filter(|saved| url.password().is_none() && (name.is_empty() || name == saved.username));
        // Whoever puts it into the address has always seen it sent at once.
        let is_eager = saved.is_none() && !name.is_empty();
        let mut login = saved.or_else(|| own_login(&url).map(Arc::new));
        let mut redirects = Vec::new();
        for _ in 0..=MAX_REDIRECTS {
            let (response, connection) =
                self.send_with_login(&url, &headers, &route, login.as_deref(), is_eager).await?;
            let location = response.headers().get(LOCATION).map(header_text);
            if let (301 | 302 | 303 | 307 | 308, Some(location)) = (response.status().as_u16(), location) {
                let next =
                    url.join(&location).map_err(|_| permanent("the server sent an invalid redirect"))?;
                let next = parse_url(next.as_str())?;
                if !may_share_credentials(&url, &next) {
                    login = None;
                    headers = headers
                        .into_iter()
                        .filter_map(|(name, value)| Some((name?, value)))
                        .filter(|(name, _)| is_safe_header(name.as_str()))
                        .collect();
                }
                let page = headers.remove(REFERER);
                let page = page.and_then(|page| links::referrer_for(page.to_str().ok()?, next.as_str()));
                if let Some(page) = page.and_then(|page| HeaderValue::from_str(&page).ok()) {
                    headers.insert(REFERER, page);
                }
                redirects.push(Redirect {
                    url: std::mem::replace(&mut url, next).into(),
                    headers: header_list(response.headers()),
                    address: connection.address,
                });
                route.public_only |= route.public_redirects;
                if url.scheme() == "ftp" {
                    let headers = header_list(&headers);
                    let answer = self.ftp.fetch(&Request { url: url.into(), headers, route }).await;
                    return answer
                        .map(|answer| Response { redirects, ..answer })
                        .map_err(|error| error.error);
                }
                continue;
            }
            let (parts, incoming) = response.into_parts();
            let mut headers = header_list(&parts.headers);
            if parts.status == 401
                && let Some(login) = login
                && challenge_of(&parts.headers).is_some()
            {
                headers.push((MESSAGE.to_owned(), login.refusal(&url)));
            }
            return Ok(Response {
                status: parts.status.as_u16(),
                headers,
                address: connection.address,
                redirects,
                body: Box::new(HttpBody {
                    incoming,
                    connection: Some(connection),
                    origin: Origin::of(&url)?,
                    pool: self.pool.clone(),
                }),
                url: url.into(),
            });
        }
        Err(permanent("the server redirects in circles"))
    }

    /// Tells the server who is asking, if it wants to know.
    async fn send_with_login(
        &self,
        url: &Url,
        headers: &HeaderMap,
        route: &Route,
        login: Option<&Credentials>,
        is_eager: bool,
    ) -> Result<(hyper::Response<Incoming>, Connection), TransportError> {
        let is_encrypted = url.scheme() == "https";
        let login = login.filter(|_| !headers.contains_key(AUTHORIZATION));
        let Some(login) = login.filter(|login| login.may_be_sent(is_encrypted)) else {
            return self.send(url, headers, route).await;
        };
        let target = &url[Position::BeforePath..Position::AfterQuery];
        let place = format!("{} {}", &url[Position::BeforeHost..Position::BeforePath], url.scheme());
        let known = self.challenges.lock().unwrap().get(&place).cloned();
        let mut challenge = known.or_else(|| is_eager.then(|| Arc::new(Challenge::Basic)));
        let mut attempts = 0;
        loop {
            let mut headers = headers.clone();
            if let Some(challenge) = &challenge {
                login.is_sent(is_encrypted);
                let answer = challenge.answer("GET", target, &login.username, &login.password);
                let mut answer = HeaderValue::from_str(&answer)
                    .or_else(|_| HeaderValue::from_bytes(answer.as_bytes()))
                    .map_err(|_| permanent("the name or password is not valid"))?;
                answer.set_sensitive(true);
                headers.insert(AUTHORIZATION, answer);
            }
            let (response, connection) = self.send(url, &headers, route).await?;
            attempts += 1;
            if response.status() != 401 || attempts > 2 {
                return Ok((response, connection));
            }
            let wanted = challenge_of(response.headers());
            let Some(wanted) = wanted.filter(|new| !challenge.as_ref().is_some_and(|old| new.repeats(old)))
            else {
                return Ok((response, connection));
            };
            let wanted = Arc::new(wanted);
            {
                let mut challenges = self.challenges.lock().unwrap();
                if challenges.len() >= MAX_CHALLENGES {
                    challenges.clear();
                }
                challenges.insert(place.clone(), wanted.clone());
            }
            challenge = Some(wanted);
            self.reuse(response, connection, Origin::of(url)?).await;
        }
    }

    /// Reads the rest of an answer that nobody needs, if that is quick.
    async fn reuse(&self, response: hyper::Response<Incoming>, connection: Connection, origin: Origin) {
        let mut incoming = response.into_body();
        let rest = async {
            let mut length = 0;
            while let Some(frame) = incoming.frame().await {
                length += frame.ok()?.data_ref().map_or(0, Bytes::len);
                (length <= MAX_REFUSAL).then_some(())?;
            }
            Some(())
        };
        if let Ok(Some(())) = timeout(REFUSAL_TIMEOUT, rest).await {
            self.pool.put(origin, connection);
        }
    }

    async fn send(
        &self,
        url: &Url,
        headers: &HeaderMap,
        route: &Route,
    ) -> Result<(hyper::Response<Incoming>, Connection), TransportError> {
        let origin = Origin::of(url)?;
        let generation = self.network.generation();
        while let Some(mut connection) = self.pool.take(&origin, route, generation) {
            // The server may close an idle connection at any moment; that is no reason to fail.
            if connection.sender.ready().await.is_ok()
                && let Ok(response) = connection.send(url, headers).await
            {
                return self.check_proxy(response, connection, url, headers, route).await;
            }
        }
        let mut connection = self.connect(&origin, route, generation).await?;
        let response = connection.send(url, headers).await.map_err(|error| lost(&origin, error))?;
        self.check_proxy(response, connection, url, headers, route).await
    }

    /// A proxy that passes on whole requests may want to know who is asking.
    async fn check_proxy(
        &self,
        mut response: hyper::Response<Incoming>,
        mut connection: Connection,
        url: &Url,
        headers: &HeaderMap,
        route: &Route,
    ) -> Result<(hyper::Response<Incoming>, Connection), TransportError> {
        let Some(proxy) = connection.forward.clone() else { return Ok((response, connection)) };
        for _ in 0..PROXY_ATTEMPTS {
            if response.status() != 407 {
                return Ok((response, connection));
            }
            let wanted = response.headers().get_all(PROXY_AUTHENTICATE).iter();
            let wanted = wanted.filter_map(|value| value.to_str().ok());
            let wanted = proxy.next_challenge(wanted, connection.challenge.as_deref())?;
            self.network.learn_challenge(&proxy, wanted);
            let origin = Origin::of(url)?;
            connection = self.connect(&origin, route, connection.generation).await?;
            response = connection.send(url, headers).await.map_err(|error| lost(&origin, error))?;
        }
        Err(proxy.refusal())
    }

    async fn connect(
        &self,
        origin: &Origin,
        route: &Route,
        generation: u64,
    ) -> Result<Connection, TransportError> {
        let target = Target { family: origin.family, host: &origin.host, port: origin.port };
        let may_forward = origin.family != Family::Https;
        let opened = self.network.open(target, route, may_forward).await?;
        if origin.family == Family::Ftp && opened.forward.is_none() {
            return Err(permanent("only a proxy can fetch this over HTTP"));
        }
        let mut stream = opened.stream;
        if origin.family == Family::Https {
            stream = self.network.encrypt(stream, &origin.host, self.network.tls_config().await?).await?;
        }
        let (sender, driver) = handshake(stream).await?;
        let challenge = opened.forward.as_ref().and_then(|proxy| self.network.proxy_challenge(proxy));
        let address = opened.way.address();
        Ok(Connection { sender, driver, address, forward: opened.forward, challenge, generation })
    }
}

fn challenge_of(headers: &HeaderMap) -> Option<Challenge> {
    best_challenge(headers.get_all(WWW_AUTHENTICATE).iter().filter_map(|value| value.to_str().ok()))
}

fn lost(origin: &Origin, error: SendError) -> TransportError {
    match error {
        SendError::Request(error) => error,
        SendError::Connection(error) => {
            transient(format!("no response from {}: {}", origin.host, root_cause(&error)))
        }
    }
}

/// The name and password in an address.
fn own_login(url: &Url) -> Option<Credentials> {
    let has_login = !url.username().is_empty() || url.password().is_some();
    has_login.then(|| {
        Credentials::new(percent_decode(url.username()), percent_decode(url.password().unwrap_or_default()))
    })
}

impl Transport for HttpTransport {
    fn get<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<Response, TransportError>> {
        Box::pin(self.fetch(request))
    }

    fn set_proxy(&self, proxy: &ProxySettings) {
        self.network.set_proxy(proxy);
    }
}

async fn handshake(stream: BoxedStream) -> Result<(SendRequest<Empty<Bytes>>, AbortHandle), TransportError> {
    let (sender, driver) = http1::Builder::new()
        .max_buf_size(READ_BUFFER)
        .title_case_headers(true)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|error| transient(root_cause(&error)))?;
    // Its errors also surface on the request or body that they affect.
    let driver = tokio::spawn(async move { driver.await.unwrap_or_default() });
    Ok((sender, driver.abort_handle()))
}

/// Closes when dropped.
struct Connection {
    sender: SendRequest<Empty<Bytes>>,
    driver: AbortHandle,
    /// Of the server, if it is known.
    address: Option<IpAddr>,
    /// Takes whole requests at the other end.
    forward: Option<Arc<Proxy>>,
    /// How it wants to be told the password, if it has asked.
    challenge: Option<Arc<Challenge>>,
    /// Of the network settings when it was opened.
    generation: u64,
}

enum SendError {
    /// It was not sent.
    Request(TransportError),
    Connection(hyper::Error),
}

impl Connection {
    async fn send(&mut self, url: &Url, headers: &HeaderMap) -> Result<hyper::Response<Incoming>, SendError> {
        let invalid = |what: &str| SendError::Request(permanent(what));
        let mut request = hyper::Request::new(Empty::new());
        *request.headers_mut() = headers.clone();
        let host = &url[Position::BeforeHost..Position::AfterPort];
        let host = HeaderValue::from_str(host).map_err(|_| invalid("invalid host name"))?;
        request.headers_mut().insert(HOST, host);
        let path = &url[Position::BeforePath..Position::AfterQuery];
        let target = match &self.forward {
            Some(proxy) => {
                let origin = &url[Position::BeforeHost..Position::BeforePath];
                let target = format!("{}://{origin}{path}", url.scheme());
                if let Some(login) = proxy.authorization(self.challenge.as_deref(), "GET", &target) {
                    let mut login = HeaderValue::from_bytes(login.as_bytes())
                        .map_err(|_| invalid("the name or password for the proxy is not valid"))?;
                    login.set_sensitive(true);
                    request.headers_mut().insert(PROXY_AUTHORIZATION, login);
                }
                target
            }
            None => path.to_owned(),
        };
        *request.uri_mut() = target.parse().map_err(|_| invalid("invalid URL"))?;
        self.sender.send_request(request).await.map_err(SendError::Connection)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

struct HttpBody {
    incoming: Incoming,
    connection: Option<Connection>,
    origin: Origin,
    pool: Arc<Pool>,
}

impl Body for HttpBody {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async move {
            loop {
                match self.incoming.frame().await {
                    Some(Ok(frame)) => {
                        if let Ok(data) = frame.into_data() {
                            return Ok(Some(data));
                        }
                    }
                    Some(Err(error)) => {
                        return Err(transient(format!("connection lost: {}", root_cause(&error))));
                    }
                    None => {
                        if let Some(connection) = self.connection.take() {
                            self.pool.put(self.origin.clone(), connection);
                        }
                        return Ok(None);
                    }
                }
            }
        })
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Origin {
    family: Family,
    host: String,
    port: u16,
}

impl Origin {
    fn of(url: &Url) -> Result<Self, TransportError> {
        let host = match url.host() {
            Some(Host::Ipv6(address)) => address.to_string(),
            Some(host) => host.to_string(),
            None => return Err(permanent("the URL has no host")),
        };
        let family = match url.scheme() {
            "https" => Family::Https,
            "ftp" => Family::Ftp,
            _ => Family::Http,
        };
        Ok(Self { family, host, port: url.port_or_known_default().unwrap_or(80) })
    }
}

/// Connections whose last response was read completely. Saves the handshakes
/// when a worker moves on to the next segment.
#[derive(Default)]
struct Pool {
    idle: Mutex<HashMap<Origin, Vec<Connection>>>,
}

impl Pool {
    fn take(&self, origin: &Origin, route: &Route, generation: u64) -> Option<Connection> {
        let mut idle = self.idle.lock().unwrap();
        let connections = idle.get_mut(origin)?;
        connections.retain(|connection| connection.generation == generation);
        let is_suitable = |connection: &Connection| match connection.address {
            Some(address) => !route.avoid.contains(&address) && (!route.public_only || is_public(address)),
            None => !route.public_only,
        };
        let connection = connections.remove(connections.iter().rposition(is_suitable)?);
        if connections.is_empty() {
            idle.remove(origin);
        }
        Some(connection)
    }

    fn put(self: &Arc<Self>, origin: Origin, connection: Connection) {
        let driver = connection.driver.clone();
        self.idle.lock().unwrap().entry(origin.clone()).or_default().push(connection);
        let pool = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(IDLE_TIMEOUT).await;
            let Some(pool) = pool.upgrade() else { return };
            let mut idle = pool.idle.lock().unwrap();
            if let Some(connections) = idle.get_mut(&origin) {
                connections.retain(|connection| connection.driver.id() != driver.id());
                if connections.is_empty() {
                    idle.remove(&origin);
                }
            }
        });
    }
}

fn parse_url(text: &str) -> Result<Url, TransportError> {
    let url = Url::parse(text).map_err(|error| permanent(format!("invalid URL: {error}")))?;
    match url.scheme() {
        "http" | "https" | "ftp" if url.has_host() => Ok(url),
        scheme => Err(permanent(format!("{scheme}: URLs are not supported"))),
    }
}

/// Same origin, or the usual upgrade from http to https on the same host.
fn may_share_credentials(from: &Url, to: &Url) -> bool {
    let upgrade =
        from.scheme() == "http" && to.scheme() == "https" && from.port().is_none() && to.port().is_none();
    from.host() == to.host()
        && (upgrade
            || (from.scheme() == to.scheme() && from.port_or_known_default() == to.port_or_known_default()))
}

fn header_map(headers: &[(String, String)]) -> Result<HeaderMap, TransportError> {
    headers
        .iter()
        .map(|(name, value)| {
            let parsed = HeaderName::from_bytes(name.as_bytes()).ok().zip(HeaderValue::from_str(value).ok());
            parsed.ok_or_else(|| permanent(format!("the {name} header is not valid")))
        })
        .collect()
}

fn header_list(headers: &HeaderMap) -> Vec<(String, String)> {
    headers.iter().map(|(name, value)| (name.as_str().to_owned(), header_text(value))).collect()
}

/// Servers put UTF-8 as well as Latin-1 into file names.
fn header_text(value: &HeaderValue) -> String {
    match std::str::from_utf8(value.as_bytes()) {
        Ok(text) => text.to_owned(),
        Err(_) => value.as_bytes().iter().map(|&byte| char::from(byte)).collect(),
    }
}

fn root_cause(error: &hyper::Error) -> String {
    let mut cause: &dyn std::error::Error = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    match cause.downcast_ref::<io::Error>() {
        Some(error) => io_text(error),
        None => cause.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn credentials_stay_with_their_origin() {
        let shares = |from, to| may_share_credentials(&url(from), &url(to));
        assert!(shares("https://a.example/x", "https://a.example/y"));
        assert!(shares("http://a.example/x", "https://a.example/x"));
        assert!(!shares("https://a.example/x", "http://a.example/x"));
        assert!(!shares("https://a.example/x", "https://b.example/x"));
        assert!(!shares("https://a.example/x", "https://sub.a.example/x"));
        assert!(!shares("http://a.example:8080/x", "http://a.example:9090/x"));
        assert!(!shares("http://a.example:8080/x", "https://a.example/x"));
    }

    #[test]
    fn only_web_urls() {
        assert!(parse_url("file:///etc/passwd").is_err());
        assert!(parse_url("nonsense").is_err());
        assert!(parse_url("https://example.com/a").is_ok());
    }
}
