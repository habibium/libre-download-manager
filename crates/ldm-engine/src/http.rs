//! Built-in [`Transport`]: HTTP/1.1 over TCP and rustls.
//!
//! Deliberately without HTTP/2, which would multiplex all segments of a
//! download onto one connection.

mod address;
mod resolver;

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{HOST, HeaderMap, HeaderName, HeaderValue, LOCATION};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::OnceCell;
use tokio::task::{AbortHandle, JoinSet};
use tokio_rustls::TlsConnector;
use url::{Host, Position, Url};

use crate::transport::{Body, BoxFuture, Redirect, Request, Response, Route, Transport, TransportError};

pub use address::is_public;
use resolver::Resolver;

const MAX_REDIRECTS: usize = 20;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Head start of each address before the next one is tried in parallel.
const NEXT_ADDRESS_DELAY: Duration = Duration::from_millis(250);
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// Hyper's default grows to 400 kB for every connection.
const READ_BUFFER: usize = 64 * 1024;

/// All that may follow a redirect to another origin. Anything else could be a
/// credential, including headers the user added.
const SAFE_HEADERS: [&str; 7] =
    ["accept", "accept-encoding", "accept-language", "if-range", "range", "referer", "user-agent"];

pub(crate) fn is_safe_header(name: &str) -> bool {
    SAFE_HEADERS.iter().any(|safe| safe.eq_ignore_ascii_case(name))
}

pub(crate) fn has_credentials(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| !url.username().is_empty() || url.password().is_some())
}

/// Whether credentials for one address may be sent to the other.
pub(crate) fn is_same_origin(from: &str, to: &str) -> bool {
    Url::parse(from).ok().zip(Url::parse(to).ok()).is_some_and(|(from, to)| may_share_credentials(&from, &to))
}

#[derive(Default)]
pub struct HttpTransport {
    tls: OnceCell<TlsConnector>,
    pool: Arc<Pool>,
    resolver: Resolver,
}

impl HttpTransport {
    pub fn new() -> Self {
        Self::default()
    }

    /// With fixed addresses for some host names, as in `/etc/hosts`.
    pub fn with_hosts(hosts: HashMap<String, Vec<SocketAddr>>) -> Self {
        Self { resolver: Resolver::new(hosts), ..Self::default() }
    }

    async fn fetch(&self, request: Request) -> Result<Response, TransportError> {
        let mut url = parse_url(&request.url)?;
        let mut headers = header_map(&request.headers)?;
        if !url.username().is_empty() && !headers.contains_key("authorization") {
            headers.insert("authorization", basic_authorization(&url)?);
        }
        let mut route = request.route;
        let mut redirects = Vec::new();
        for _ in 0..=MAX_REDIRECTS {
            let (response, connection) = self.send(&url, &headers, &route).await?;
            let location = response.headers().get(LOCATION).map(header_text);
            if let (301 | 302 | 303 | 307 | 308, Some(location)) = (response.status().as_u16(), location) {
                let next =
                    url.join(&location).map_err(|_| permanent("the server sent an invalid redirect"))?;
                let next = parse_url(next.as_str())?;
                if !may_share_credentials(&url, &next) {
                    headers = headers
                        .into_iter()
                        .filter_map(|(name, value)| Some((name?, value)))
                        .filter(|(name, _)| is_safe_header(name.as_str()))
                        .collect();
                }
                redirects.push(Redirect {
                    url: std::mem::replace(&mut url, next).into(),
                    headers: header_list(response.headers()),
                    address: Some(connection.address),
                });
                route.public_only |= route.public_redirects;
                continue;
            }
            let (parts, incoming) = response.into_parts();
            return Ok(Response {
                status: parts.status.as_u16(),
                headers: header_list(&parts.headers),
                address: Some(connection.address),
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

    async fn send(
        &self,
        url: &Url,
        headers: &HeaderMap,
        route: &Route,
    ) -> Result<(hyper::Response<Incoming>, Connection), TransportError> {
        let origin = Origin::of(url)?;
        let target = &url[Position::BeforePath..Position::AfterQuery];
        let host = &url[Position::BeforeHost..Position::AfterPort];
        let request = || {
            let mut request = hyper::Request::new(Empty::new());
            *request.uri_mut() = target.parse().map_err(|_| permanent("invalid URL"))?;
            *request.headers_mut() = headers.clone();
            let host = HeaderValue::from_str(host).map_err(|_| permanent("invalid host name"))?;
            request.headers_mut().insert(HOST, host);
            Ok(request)
        };

        while let Some(mut connection) = self.pool.take(&origin, route) {
            // The server may close an idle connection at any moment; that is no reason to fail.
            if connection.sender.ready().await.is_ok()
                && let Ok(response) = connection.sender.send_request(request()?).await
            {
                return Ok((response, connection));
            }
        }

        let mut connection = tokio::time::timeout(CONNECT_TIMEOUT, self.connect(&origin, route))
            .await
            .map_err(|_| transient(format!("{} does not answer", origin.host)))??;
        let response = connection.sender.send_request(request()?).await.map_err(|error| {
            transient(format!("no response from {}: {}", origin.host, root_cause(&error)))
        })?;
        Ok((response, connection))
    }

    async fn connect(&self, origin: &Origin, route: &Route) -> Result<Connection, TransportError> {
        let (stream, address) = self.connect_tcp(origin, route).await?;
        // Fails only on exotic sockets, and costs nothing but latency then.
        let _ = stream.set_nodelay(true);
        if !origin.https {
            return handshake(stream, address).await;
        }
        let connector = self.tls.get_or_try_init(tls_connector).await?;
        let name = ServerName::try_from(origin.host.clone()).map_err(|_| permanent("invalid host name"))?;
        let stream =
            connector.connect(name, stream).await.map_err(|error| tls_failure(&origin.host, &error))?;
        handshake(stream, address).await
    }

    async fn connect_tcp(
        &self,
        origin: &Origin,
        route: &Route,
    ) -> Result<(TcpStream, IpAddr), TransportError> {
        let host = &origin.host;
        let mut addresses = self
            .resolver
            .addresses(host, origin.port, route)
            .await
            .map_err(|_| transient(format!("cannot find the server {host}")))?;
        if route.public_only {
            addresses.retain(|address| is_public(address.ip()));
            if addresses.is_empty() {
                return Err(permanent(format!("{host} is in the local network")));
            }
        }
        let mut last_error = None;
        let mut remaining = addresses.into_iter();
        let mut started = Vec::new();
        let mut attempts = JoinSet::new();
        loop {
            let more = match remaining.next() {
                Some(address) => {
                    started.push(address);
                    attempts.spawn(async move { (address, TcpStream::connect(address).await) });
                    remaining.len() > 0
                }
                None => false,
            };
            tokio::select! {
                result = attempts.join_next() => match result {
                    Some(Ok((address, Ok(stream)))) => {
                        // Those before it have failed or are slower by more than their head start.
                        started.truncate(started.iter().position(|other| *other == address).unwrap_or(0));
                        self.resolver.avoid(host, origin.port, &started);
                        return Ok((stream, address.ip()));
                    }
                    Some(Ok((_, Err(error)))) => last_error = Some(error),
                    Some(Err(_)) => {}
                    None => break,
                },
                () = tokio::time::sleep(NEXT_ADDRESS_DELAY), if more => {}
            }
        }
        self.resolver.forget(host, origin.port);
        let reason = last_error.map_or_else(|| "no address".to_owned(), |error| io_text(&error));
        Err(transient(format!("cannot connect to {host}: {reason}")))
    }
}

impl Transport for HttpTransport {
    fn get<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<Response, TransportError>> {
        Box::pin(self.fetch(request))
    }
}

async fn tls_connector() -> Result<TlsConnector, TransportError> {
    // Reads the system's certificate store.
    let config = tokio::task::spawn_blocking(|| {
        // Deprecated for its lack of post-quantum key exchange. The alternative,
        // aws-lc, makes the engine a third larger.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_platform_verifier()?
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok::<_, rustls::Error>(config)
    })
    .await
    .map_err(|_| permanent("cannot set up TLS"))?
    .map_err(|error| permanent(format!("cannot set up TLS: {error}")))?;
    Ok(TlsConnector::from(Arc::new(config)))
}

fn tls_failure(host: &str, error: &io::Error) -> TransportError {
    use rustls::CertificateError as Certificate;

    match error.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
        Some(rustls::Error::InvalidCertificate(certificate)) => permanent(match certificate {
            Certificate::Expired | Certificate::ExpiredContext { .. } => {
                format!("the certificate of {host} has expired")
            }
            Certificate::NotValidForName | Certificate::NotValidForNameContext { .. } => {
                format!("the certificate does not belong to {host}")
            }
            Certificate::UnknownIssuer => format!("the certificate of {host} is not trusted"),
            Certificate::Revoked => format!("the certificate of {host} was revoked"),
            _ => format!("the certificate of {host} is not valid"),
        }),
        _ => transient(format!("no secure connection to {host}: {}", io_text(error))),
    }
}

async fn handshake<S>(stream: S, address: IpAddr) -> Result<Connection, TransportError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (sender, driver) = http1::Builder::new()
        .max_buf_size(READ_BUFFER)
        .title_case_headers(true)
        .handshake(TokioIo::new(stream))
        .await
        .map_err(|error| transient(root_cause(&error)))?;
    // Its errors also surface on the request or body that they affect.
    let driver = tokio::spawn(async move { driver.await.unwrap_or_default() });
    Ok(Connection { sender, driver: driver.abort_handle(), address })
}

/// Closes when dropped.
struct Connection {
    sender: SendRequest<Empty<Bytes>>,
    driver: AbortHandle,
    address: IpAddr,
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
    https: bool,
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
        let https = url.scheme() == "https";
        Ok(Self { https, host, port: url.port_or_known_default().unwrap_or(80) })
    }
}

/// Connections whose last response was read completely. Saves the handshakes
/// when a worker moves on to the next segment.
#[derive(Default)]
struct Pool {
    idle: Mutex<HashMap<Origin, Vec<Connection>>>,
}

impl Pool {
    fn take(&self, origin: &Origin, route: &Route) -> Option<Connection> {
        let mut idle = self.idle.lock().unwrap();
        let connections = idle.get_mut(origin)?;
        let is_suitable = |connection: &Connection| {
            let address = connection.address;
            !route.avoid.contains(&address) && (!route.public_only || is_public(address))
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
        "http" | "https" if url.has_host() => Ok(url),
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

fn basic_authorization(url: &Url) -> Result<HeaderValue, TransportError> {
    let decode = crate::filename::percent_decode;
    let credentials = format!("{}:{}", decode(url.username()), decode(url.password().unwrap_or_default()));
    let mut value = HeaderValue::from_str(&format!("Basic {}", base64(credentials.as_bytes())))
        .map_err(|_| permanent("invalid credentials in the URL"))?;
    value.set_sensitive(true);
    Ok(value)
}

pub(crate) fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in input.chunks(3) {
        let bits =
            chunk.iter().fold(0u32, |bits, &byte| bits << 8 | u32::from(byte)) << (8 * (3 - chunk.len()));
        for index in 0..4 {
            if index <= chunk.len() {
                output.push(char::from(ALPHABET[(bits >> (18 - 6 * index) & 63) as usize]));
            } else {
                output.push('=');
            }
        }
    }
    output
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

/// Drops the "(os error 111)" suffix.
fn io_text(error: &io::Error) -> String {
    let text = error.to_string();
    match text.find(" (os error") {
        Some(end) => text[..end].to_owned(),
        None => text,
    }
}

fn transient(message: impl Into<String>) -> TransportError {
    TransportError { message: message.into(), transient: true, retry_after: None }
}

fn permanent(message: impl Into<String>) -> TransportError {
    TransportError { message: message.into(), transient: false, retry_after: None }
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
    fn base64_padding() {
        assert_eq!(base64(b"user:pass"), "dXNlcjpwYXNz");
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b""), "");
    }

    #[test]
    fn only_web_urls() {
        assert!(parse_url("ftp://example.com/a").is_err());
        assert!(parse_url("file:///etc/passwd").is_err());
        assert!(parse_url("nonsense").is_err());
        assert!(parse_url("https://example.com/a").is_ok());
    }
}
