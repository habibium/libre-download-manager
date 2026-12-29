//! Opens connections for all protocols: directly or through a proxy, and with TLS.

mod address;
mod auth;
mod proxy;
mod resolver;

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ldm_types::ProxySettings;
use rustls::ClientConfig;
use rustls::client::Resumption;
use rustls::pki_types::ServerName;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::OnceCell;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

use crate::transport::{Route, TransportError};

pub use address::is_public;
pub(crate) use auth::{Challenge, base64, best_challenge};
use proxy::{Ask, Proxies};
pub(crate) use proxy::{Family, Proxy, check_settings};
pub use proxy::{proxy_for, set_system_proxy};
use resolver::Resolver;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Head start of each address before the next one is tried in parallel.
const NEXT_ADDRESS_DELAY: Duration = Duration::from_millis(250);
/// Without a login, with it, and once more if the question was an old one.
pub(crate) const PROXY_ATTEMPTS: usize = 3;
/// Through a proxy, one after the other.
const NEXT_ADDRESS_TIMEOUT: Duration = Duration::from_secs(8);
/// Otherwise routers forget connections on which nothing happens, such as the one for the commands
/// while a large file arrives over another.
const KEEP_ALIVE: Duration = Duration::from_secs(45);

pub(crate) trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

pub(crate) type BoxedStream = Box<dyn Stream>;

/// Where to connect to.
#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    /// Decides which proxy is asked.
    pub family: Family,
    pub host: &'a str,
    pub port: u16,
}

pub(crate) struct Opened {
    pub stream: BoxedStream,
    pub way: Way,
    /// The other end is this proxy, which takes requests for any server.
    pub forward: Option<Arc<Proxy>>,
}

/// How a server was reached, to reach the same one again.
#[derive(Clone)]
pub(crate) struct Way {
    proxy: Option<Arc<Proxy>>,
    host: String,
    /// Of the server, unless only the proxy knows it.
    address: Option<SocketAddr>,
}

impl Way {
    pub fn address(&self) -> Option<IpAddr> {
        self.address.map(|address| address.ip())
    }
}

#[derive(Default)]
pub(crate) struct Network {
    tls: OnceCell<Arc<ClientConfig>>,
    resolver: Resolver,
    proxies: Proxies,
    /// Counts the changes of the settings. Older connections are not used again.
    generation: AtomicU64,
    challenges: Mutex<HashMap<Proxy, Arc<Challenge>>>,
}

impl Network {
    /// With fixed addresses for some host names, as in `/etc/hosts`.
    pub fn with_hosts(hosts: HashMap<String, Vec<SocketAddr>>) -> Self {
        Self { resolver: Resolver::new(hosts), ..Self::default() }
    }

    pub fn set_proxy(&self, settings: &ProxySettings) {
        if self.proxies.set(settings) {
            self.challenges.lock().unwrap().clear();
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Without TLS. With `may_forward`, a proxy for HTTP is only connected to, and gets the whole
    /// request.
    pub async fn open(
        &self,
        target: Target<'_>,
        route: &Route,
        may_forward: bool,
    ) -> Result<Opened, TransportError> {
        timeout(CONNECT_TIMEOUT, self.open_patiently(target, route, may_forward))
            .await
            .unwrap_or_else(|_| Err(transient(format!("{} does not answer", target.host))))
    }

    async fn open_patiently(
        &self,
        target: Target<'_>,
        route: &Route,
        may_forward: bool,
    ) -> Result<Opened, TransportError> {
        let Target { family, host, port } = target;
        let way = |proxy, address| Way { proxy, host: host.to_owned(), address };
        let Some(proxy) = self.proxies.for_target(family, host, port)? else {
            let addresses = self.addresses(host, port, route).await?;
            let (stream, address) = self.connect(host, port, addresses).await?;
            return Ok(Opened { stream: Box::new(stream), way: way(None, Some(address)), forward: None });
        };
        if proxy.takes_requests() && may_forward && !route.public_only {
            let stream = self.connect_to_proxy(&proxy).await?;
            return Ok(Opened { stream, way: way(None, None), forward: Some(proxy) });
        }
        // A stranger must not send us into the network of the proxy either, which is mostly our own. Only
        // an address that was looked up here can be judged, so the proxy gets that instead of the name.
        let addresses = match host.parse::<IpAddr>() {
            Ok(ip) if route.public_only && !is_public(ip) => return Err(inside(host)),
            Ok(ip) => vec![SocketAddr::new(ip, port)],
            Err(_) if route.public_only && proxy.finds_names() => {
                return Err(permanent(format!(
                    "the proxy looks up names itself, so it is unknown whether {host} is in its own network"
                )));
            }
            Err(_) if route.public_only || !proxy.takes_names() => self.addresses(host, port, route).await?,
            Err(_) => {
                let stream = self.tunnel(&proxy, Ask::Name(host, port), host).await?;
                return Ok(Opened { stream, way: way(Some(proxy), None), forward: None });
            }
        };
        let mut result = Err(transient(format!("cannot connect to {host}: no address")));
        for address in addresses {
            match timeout(NEXT_ADDRESS_TIMEOUT, self.tunnel(&proxy, Ask::Address(address), host)).await {
                Ok(Ok(stream)) => {
                    return Ok(Opened { stream, way: way(Some(proxy), Some(address)), forward: None });
                }
                Ok(Err(error)) if !error.transient => return Err(error),
                Ok(Err(error)) => result = Err(error),
                Err(_) => result = Err(transient(format!("{host} does not answer"))),
            }
        }
        result
    }

    /// Another connection to the very same server, at another port.
    pub async fn open_beside(&self, way: &Way, port: u16) -> Result<BoxedStream, TransportError> {
        let host = way.host.as_str();
        let address = way.address.map(|mut address| {
            address.set_port(port);
            address
        });
        let opening = async {
            match (&way.proxy, address) {
                (Some(proxy), Some(address)) => self.tunnel(proxy, Ask::Address(address), host).await,
                (Some(proxy), None) => self.tunnel(proxy, Ask::Name(host, port), host).await,
                (None, Some(address)) => {
                    let (stream, _) = self.connect(host, port, vec![address]).await?;
                    Ok(Box::new(stream) as BoxedStream)
                }
                (None, None) => Err(permanent("the address of the server is unknown")),
            }
        };
        let late = || Err(transient(format!("{host} does not answer")));
        timeout(CONNECT_TIMEOUT, opening).await.unwrap_or_else(|_| late())
    }

    /// The way leads over a proxy that could fetch the file itself instead.
    pub fn could_forward(&self, target: Target<'_>) -> bool {
        let proxy = self.proxies.for_target(target.family, target.host, target.port);
        proxy.is_ok_and(|proxy| proxy.is_some_and(|proxy| proxy.takes_requests()))
    }

    /// `host` is what the user knows the server by.
    async fn tunnel(&self, proxy: &Proxy, ask: Ask<'_>, host: &str) -> Result<BoxedStream, TransportError> {
        for _ in 0..PROXY_ATTEMPTS {
            let mut stream = self.connect_to_proxy(proxy).await?;
            let known = self.proxy_challenge(proxy);
            match proxy.ask(&mut stream, ask, host, known.as_deref()).await? {
                None => return Ok(stream),
                Some(wanted) => self.learn_challenge(proxy, wanted),
            }
        }
        Err(proxy.refusal())
    }

    /// How a proxy wants to be told the password. Nothing is sent before it has asked, because it may not
    /// want to see it in the clear.
    pub fn proxy_challenge(&self, proxy: &Proxy) -> Option<Arc<Challenge>> {
        self.challenges.lock().unwrap().get(proxy).cloned()
    }

    pub fn learn_challenge(&self, proxy: &Proxy, challenge: Challenge) {
        self.challenges.lock().unwrap().insert(proxy.clone(), Arc::new(challenge));
    }

    async fn connect_to_proxy(&self, proxy: &Proxy) -> Result<BoxedStream, TransportError> {
        let error = |error: TransportError| TransportError {
            message: format!("the proxy cannot be reached: {}", error.message),
            ..error
        };
        let (host, port) = proxy.address();
        let addresses = self.addresses(host, port, &Route::default()).await.map_err(error)?;
        let (stream, _) = self.connect(host, port, addresses).await.map_err(error)?;
        if !proxy.is_encrypted() {
            return Ok(Box::new(stream));
        }
        let config = self.tls_config().await?;
        self.encrypt(Box::new(stream), host, config).await.map_err(error)
    }

    /// In the order in which to try them.
    async fn addresses(
        &self,
        host: &str,
        port: u16,
        route: &Route,
    ) -> Result<Vec<SocketAddr>, TransportError> {
        let found = self.resolver.addresses(host, port, route).await;
        let mut addresses = found.map_err(|_| transient(format!("cannot find the server {host}")))?;
        if route.public_only {
            addresses.retain(|address| is_public(address.ip()));
            if addresses.is_empty() {
                return Err(inside(host));
            }
        }
        Ok(addresses)
    }

    async fn connect(
        &self,
        host: &str,
        port: u16,
        addresses: Vec<SocketAddr>,
    ) -> Result<(TcpStream, SocketAddr), TransportError> {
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
                        self.resolver.avoid(host, port, &started);
                        // Both fail only on exotic sockets, and cost little then.
                        let _ = stream.set_nodelay(true);
                        let keep_alive = socket2::TcpKeepalive::new().with_time(KEEP_ALIVE);
                        let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&keep_alive);
                        return Ok((stream, address));
                    }
                    Some(Ok((_, Err(error)))) => last_error = Some(error),
                    Some(Err(_)) => {}
                    None => break,
                },
                () = tokio::time::sleep(NEXT_ADDRESS_DELAY), if more => {}
            }
        }
        self.resolver.forget(host, port);
        let reason = last_error.map_or_else(|| "no address".to_owned(), |error| io_text(&error));
        Err(transient(format!("cannot connect to {host}: {reason}")))
    }

    /// Checks certificates like the system, and speaks HTTP/1.1.
    pub async fn tls_config(&self) -> Result<Arc<ClientConfig>, TransportError> {
        self.tls.get_or_try_init(tls_config).await.cloned()
    }

    /// For protocols in which one connection continues the session of another, as some FTP servers
    /// demand. Remembers sessions for nobody else.
    pub async fn tls_config_of_its_own(&self) -> Result<Arc<ClientConfig>, TransportError> {
        let mut config = (*self.tls_config().await?).clone();
        config.alpn_protocols.clear();
        config.resumption = Resumption::in_memory_sessions(16);
        Ok(Arc::new(config))
    }

    pub async fn encrypt(
        &self,
        stream: BoxedStream,
        host: &str,
        config: Arc<ClientConfig>,
    ) -> Result<BoxedStream, TransportError> {
        let name = ServerName::try_from(host.to_owned()).map_err(|_| permanent("invalid host name"))?;
        let connected = timeout(CONNECT_TIMEOUT, TlsConnector::from(config).connect(name, stream));
        match connected.await {
            Ok(Ok(stream)) => Ok(Box::new(stream)),
            Ok(Err(error)) => Err(tls_failure(host, &error)),
            Err(_) => Err(transient(format!("{host} does not answer"))),
        }
    }
}

fn inside(host: &str) -> TransportError {
    permanent(format!("{host} is in the local network"))
}

async fn tls_config() -> Result<Arc<ClientConfig>, TransportError> {
    // Reads the system's certificate store.
    let config = tokio::task::spawn_blocking(|| {
        // Deprecated for its lack of post-quantum key exchange. The alternative,
        // aws-lc, makes the engine a third larger.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_platform_verifier()?
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok::<_, rustls::Error>(config)
    })
    .await
    .map_err(|_| permanent("cannot set up TLS"))?
    .map_err(|error| permanent(format!("cannot set up TLS: {error}")))?;
    Ok(Arc::new(config))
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

/// Drops the "(os error 111)" suffix.
pub(crate) fn io_text(error: &io::Error) -> String {
    let text = error.to_string();
    match text.find(" (os error") {
        Some(end) => text[..end].to_owned(),
        None => text,
    }
}

pub(crate) fn transient(message: impl Into<String>) -> TransportError {
    TransportError { message: message.into(), transient: true, retry_after: None }
}

pub(crate) fn permanent(message: impl Into<String>) -> TransportError {
    TransportError { message: message.into(), transient: false, retry_after: None }
}
