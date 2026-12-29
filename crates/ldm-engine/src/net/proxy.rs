//! Which proxy a connection takes, and how to ask it for one.

#[cfg_attr(target_vendor = "apple", path = "proxy/apple.rs")]
#[cfg_attr(windows, path = "proxy/windows.rs")]
#[cfg_attr(not(any(target_vendor = "apple", windows)), path = "proxy/other.rs")]
mod system;

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ldm_types::{ProxyMode, ProxySettings};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::{Host, Url};

use super::auth::{Challenge, best_challenge};
use super::{BoxedStream, address::is_public, io_text, permanent, transient};
use crate::filename::percent_decode;
use crate::transport::TransportError;

/// Somebody may change the settings of the system at any time.
const SYSTEM_LIFETIME: Duration = Duration::from_secs(5);
const MAX_ANSWER: usize = 16 * 1024;
/// Only this computer or its network knows them.
const PRIVATE_NAMES: [&str; 6] = [".localhost", ".local", ".lan", ".internal", ".home.arpa", ".localdomain"];

/// What a system or environment may set a proxy of its own for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Family {
    Http,
    Https,
    Ftp,
}

/// `Debug` is missing on purpose, because of the password.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Proxy {
    kind: Kind,
    host: String,
    port: u16,
    login: Option<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Http,
    /// The same over TLS.
    Https,
    /// Gets the address of the server from us.
    Socks,
    /// Looks up names itself.
    SocksWithNames,
}

/// What a proxy is asked to connect to.
#[derive(Clone, Copy)]
pub(super) enum Ask<'a> {
    Name(&'a str, u16),
    Address(SocketAddr),
}

impl Ask<'_> {
    fn port(self) -> u16 {
        match self {
            Self::Name(_, port) => port,
            Self::Address(address) => address.port(),
        }
    }
}

impl Proxy {
    /// The error is fit for the user and does not repeat a password.
    pub fn parse(address: &str) -> Result<Self, String> {
        let address = address.trim();
        let wrong = || "this is not the address of a proxy".to_owned();
        let (scheme, rest) = address.split_once("://").unwrap_or(("http", address));
        let (kind, usual_port) = match scheme.to_ascii_lowercase().as_str() {
            "http" => (Kind::Http, 80),
            "https" => (Kind::Https, 443),
            "socks5" | "socks" => (Kind::Socks, 1080),
            "socks5h" => (Kind::SocksWithNames, 1080),
            "socks4" | "socks4a" => return Err("only version 5 of SOCKS is supported".to_owned()),
            _ => return Err(wrong()),
        };
        // Read as one kind that the standard knows, so that names and ports are checked the same way. This
        // one has another usual port than all of them.
        let url = Url::parse(&format!("ftp://{rest}")).map_err(|_| wrong())?;
        let is_plain = matches!(url.path(), "" | "/") && url.query().is_none() && url.fragment().is_none();
        let host = match url.host() {
            Some(Host::Ipv6(address)) => address.to_string(),
            Some(host) => host.to_string(),
            None => return Err(wrong()),
        };
        if !is_plain || host.is_empty() {
            return Err(wrong());
        }
        let has_port_21 = rest.trim_end_matches('/').ends_with(":21");
        let port = url.port().unwrap_or(if has_port_21 { 21 } else { usual_port });
        let has_login = !url.username().is_empty() || url.password().is_some();
        let login = has_login
            .then(|| (percent_decode(url.username()), percent_decode(url.password().unwrap_or_default())));
        if login.as_ref().is_some_and(|(name, password)| name.len() > 255 || password.len() > 255) {
            return Err("the name or password for the proxy is too long".to_owned());
        }
        Ok(Self { kind, host, port, login })
    }

    /// As other programs take it.
    pub fn url(&self) -> String {
        let scheme = match self.kind {
            Kind::Http => "http",
            Kind::Https => "https",
            Kind::Socks => "socks5",
            Kind::SocksWithNames => "socks5h",
        };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        let escaped = |text: &str| -> String {
            url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>().replace('+', "%20")
        };
        let login =
            self.login.as_ref().map(|(name, password)| format!("{}:{}@", escaped(name), escaped(password)));
        format!("{scheme}://{}{host}:{}", login.unwrap_or_default(), self.port)
    }

    pub(super) fn address(&self) -> (&str, u16) {
        (&self.host, self.port)
    }

    pub(super) fn is_encrypted(&self) -> bool {
        self.kind == Kind::Https
    }

    /// Whole requests, which it sends on. Many only allow connections of our own for HTTPS.
    pub(super) fn takes_requests(&self) -> bool {
        matches!(self.kind, Kind::Http | Kind::Https)
    }

    /// Instead of addresses.
    pub(super) fn takes_names(&self) -> bool {
        self.kind != Kind::Socks
    }

    /// And the user has said that nobody else may look them up.
    pub(super) fn finds_names(&self) -> bool {
        self.kind == Kind::SocksWithNames
    }

    /// `None` if there is no login, or nobody has asked for it.
    pub fn authorization(&self, challenge: Option<&Challenge>, method: &str, uri: &str) -> Option<String> {
        let (name, password) = self.login.as_ref()?;
        Some(challenge?.answer(method, uri, name, password))
    }

    /// What it wants to see after its answer 407 to a request with an answer to `known`. An error if a login
    /// does not help.
    pub fn next_challenge<'a>(
        &self,
        wanted: impl Iterator<Item = &'a str>,
        known: Option<&Challenge>,
    ) -> Result<Challenge, TransportError> {
        let new = best_challenge(wanted).filter(|new| known.is_none_or(|known| !new.repeats(known)));
        new.filter(|_| self.login.is_some()).ok_or_else(|| self.refusal())
    }

    pub fn refusal(&self) -> TransportError {
        permanent(match self.login {
            Some(_) => "the proxy refuses the name or password",
            None => "the proxy wants a name and a password",
        })
    }

    /// Makes `stream` a connection to the server. If the proxy wants to be asked in another way, this
    /// returns how, and the stream is of no more use.
    pub(super) async fn ask(
        &self,
        stream: &mut BoxedStream,
        ask: Ask<'_>,
        host: &str,
        challenge: Option<&Challenge>,
    ) -> Result<Option<Challenge>, TransportError> {
        let lost = |error: io::Error| match error.kind() {
            io::ErrorKind::UnexpectedEof => transient("the proxy has closed the connection"),
            _ => transient(format!("connection to the proxy lost: {}", io_text(&error))),
        };
        match self.kind {
            Kind::Http | Kind::Https => self.connect(stream, ask, host, challenge).await,
            Kind::Socks | Kind::SocksWithNames => {
                let reply = self.socks(stream, ask).await.map_err(lost)?;
                reply.map(|()| None).map_err(|refusal| self.socks_error(refusal, host))
            }
        }
    }

    async fn connect(
        &self,
        stream: &mut BoxedStream,
        ask: Ask<'_>,
        host: &str,
        challenge: Option<&Challenge>,
    ) -> Result<Option<Challenge>, TransportError> {
        let target = match ask {
            Ask::Name(name, port) if name.contains(':') => format!("[{name}]:{port}"),
            Ask::Name(name, port) => format!("{name}:{port}"),
            Ask::Address(address) => address.to_string(),
        };
        let login = self.authorization(challenge, "CONNECT", &target);
        let login = login.map(|login| format!("Proxy-Authorization: {login}\r\n")).unwrap_or_default();
        let request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{login}\r\n");
        let head = async {
            stream.write_all(request.as_bytes()).await?;
            stream.flush().await?;
            // Byte by byte, because what follows belongs to the server, which may be the first to talk.
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") && !head.ends_with(b"\n\n") {
                if head.len() > MAX_ANSWER {
                    return Err(io::Error::other("the answer is too long"));
                }
                head.push(stream.read_u8().await?);
            }
            Ok(String::from_utf8_lossy(&head).into_owned())
        };
        let head = head.await.map_err(|error: io::Error| match error.kind() {
            io::ErrorKind::UnexpectedEof => transient("the proxy has closed the connection"),
            _ => transient(format!("connection to the proxy lost: {}", io_text(&error))),
        })?;
        let mut lines = head.lines();
        let mut start = lines.next().unwrap_or_default().splitn(3, ' ');
        let is_http = start.next().is_some_and(|version| version.starts_with("HTTP/1."));
        let status: u16 = start.next().and_then(|status| status.parse().ok()).unwrap_or(0);
        if !is_http || status < 100 {
            return Err(permanent("the answer of the proxy makes no sense"));
        }
        if (200..300).contains(&status) {
            return Ok(None);
        }
        if status == 407 {
            let wanted = lines.filter_map(|line| line.split_once(':'));
            let wanted = wanted.filter(|(name, _)| name.trim().eq_ignore_ascii_case("proxy-authenticate"));
            return self.next_challenge(wanted.map(|(_, value)| value.trim()), challenge).map(Some);
        }
        let reason = hyper::StatusCode::from_u16(status).ok().and_then(|status| status.canonical_reason());
        let message =
            format!("the proxy does not connect to {host}: {status} {}", reason.unwrap_or_default());
        let is_transient = status >= 500 || matches!(status, 408 | 429);
        Err(TransportError {
            message: message.trim_end().to_owned(),
            transient: is_transient,
            retry_after: None,
        })
    }

    /// RFC 1928 and 1929. The inner error is the refusal of the proxy.
    async fn socks(&self, stream: &mut BoxedStream, ask: Ask<'_>) -> io::Result<Result<(), Refusal>> {
        let methods: &[u8] = if self.login.is_some() { &[5, 2, 0, 2] } else { &[5, 1, 0] };
        stream.write_all(methods).await?;
        stream.flush().await?;
        let mut choice = [0; 2];
        stream.read_exact(&mut choice).await?;
        match (choice, &self.login) {
            ([5, 0], _) => {}
            ([5, 2], Some((name, password))) => {
                let mut login = vec![1, name.len() as u8];
                login.extend_from_slice(name.as_bytes());
                login.push(password.len() as u8);
                login.extend_from_slice(password.as_bytes());
                stream.write_all(&login).await?;
                stream.flush().await?;
                let mut answer = [0; 2];
                stream.read_exact(&mut answer).await?;
                if answer[1] != 0 {
                    return Ok(Err(Refusal::Login));
                }
            }
            ([5, _], _) => return Ok(Err(Refusal::Login)),
            _ => return Ok(Err(Refusal::NoSocks)),
        }
        let mut request = vec![5, 1, 0];
        let ip = match ask {
            Ask::Address(address) => Some(address.ip()),
            Ask::Name(name, _) => name.parse().ok(),
        };
        match (ip, ask) {
            (Some(IpAddr::V4(ip)), _) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            (Some(IpAddr::V6(ip)), _) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
            (None, Ask::Name(name, _)) => {
                let Ok(length) = u8::try_from(name.len()) else { return Ok(Err(Refusal::Code(4))) };
                request.extend_from_slice(&[3, length]);
                request.extend_from_slice(name.as_bytes());
            }
            (None, Ask::Address(_)) => {}
        }
        request.extend_from_slice(&ask.port().to_be_bytes());
        stream.write_all(&request).await?;
        stream.flush().await?;
        let mut answer = [0; 4];
        stream.read_exact(&mut answer).await?;
        if answer[0] != 5 {
            return Ok(Err(Refusal::NoSocks));
        }
        if answer[1] != 0 {
            return Ok(Err(Refusal::Code(answer[1])));
        }
        // The address that the proxy uses, of which nobody needs to know.
        let length = match answer[3] {
            1 => 4,
            4 => 16,
            3 => usize::from(stream.read_u8().await?),
            _ => return Ok(Err(Refusal::NoSocks)),
        };
        let mut rest = vec![0; length + 2];
        stream.read_exact(&mut rest).await?;
        Ok(Ok(()))
    }

    fn socks_error(&self, refusal: Refusal, host: &str) -> TransportError {
        let (reason, is_transient) = match refusal {
            Refusal::Login => return self.refusal(),
            Refusal::NoSocks => return permanent("this is not a SOCKS5 proxy"),
            Refusal::Code(2) => ("not allowed by its rules", false),
            Refusal::Code(3) => ("the network is unreachable", true),
            Refusal::Code(4) => ("the server cannot be found", true),
            Refusal::Code(5) => ("connection refused", true),
            Refusal::Code(6) => ("the server does not answer", true),
            Refusal::Code(7) => ("it only passes on other kinds of connections", false),
            // Another address may be of the other kind.
            Refusal::Code(8) => ("it does not know this kind of address", true),
            Refusal::Code(_) => ("it does not say why", true),
        };
        let message = format!("the proxy does not connect to {host}: {reason}");
        TransportError { message, transient: is_transient, retry_after: None }
    }
}

enum Refusal {
    Login,
    NoSocks,
    Code(u8),
}

/// Of a system or environment, for each family of protocols.
#[derive(Clone, Default)]
struct Rules {
    http: Option<Choice>,
    https: Option<Choice>,
    ftp: Option<Choice>,
    bypass: Vec<String>,
}

/// An address that makes no sense must not lead around the proxy that somebody wanted.
type Choice = Result<Arc<Proxy>, String>;

impl Rules {
    fn read(get: impl Fn(&str) -> Option<String>) -> Self {
        let variable = |name: &str| {
            let value = get(name).or_else(|| get(&name.to_ascii_uppercase()));
            value.map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
        };
        let all = variable("all_proxy");
        let proxy = |name: &str| variable(name).or_else(|| all.clone()).map(|address| choice(&address));
        Self {
            http: proxy("http_proxy"),
            https: proxy("https_proxy"),
            ftp: proxy("ftp_proxy"),
            bypass: variable("no_proxy").map(|list| entries(&list)).unwrap_or_default(),
        }
    }

    fn told(address: &str, bypass: Vec<String>) -> Self {
        let proxy = Some(choice(address));
        Self { http: proxy.clone(), https: proxy.clone(), ftp: proxy, bypass }
    }

    fn is_empty(&self) -> bool {
        self.http.is_none() && self.https.is_none() && self.ftp.is_none()
    }
}

fn choice(address: &str) -> Choice {
    Proxy::parse(address).map(Arc::new)
}

fn entries(list: &str) -> Vec<String> {
    list.split([',', ';', ' ']).filter(|entry| !entry.is_empty()).map(str::to_owned).collect()
}

/// The settings, and what they mean for a connection.
#[derive(Default)]
pub(super) struct Proxies {
    settings: Mutex<ProxySettings>,
    system: Mutex<Option<(Instant, Rules)>>,
}

impl Proxies {
    /// False if nothing has changed.
    pub fn set(&self, settings: &ProxySettings) -> bool {
        let mut current = self.settings.lock().unwrap();
        let is_new = *current != *settings;
        current.clone_from(settings);
        is_new
    }

    /// `None` stands for a direct connection.
    pub fn for_target(
        &self,
        family: Family,
        host: &str,
        port: u16,
    ) -> Result<Option<Arc<Proxy>>, TransportError> {
        let settings = self.settings.lock().unwrap().clone();
        let rules = || {
            let mut known = self.system.lock().unwrap();
            match &*known {
                Some((since, rules)) if since.elapsed() < SYSTEM_LIFETIME => rules.clone(),
                _ => known.insert((Instant::now(), of_system())).1.clone(),
            }
        };
        choose(&settings, rules, family, host, port).map_err(permanent)
    }
}

/// The proxy for an address, for programs that make connections themselves. It may hold a password. An error
/// means that they must not go around it either.
pub fn proxy_for(settings: &ProxySettings, address: &str) -> Result<Option<String>, String> {
    let Some((url, _)) = crate::links::read(address) else { return Ok(None) };
    let family = match url.scheme() {
        "ftp" => Family::Ftp,
        "https" => Family::Https,
        _ => Family::Http,
    };
    let host = match url.host() {
        Some(Host::Ipv6(address)) => address.to_string(),
        host => host.map(|host| host.to_string()).unwrap_or_default(),
    };
    let port = url.port_or_known_default().unwrap_or(0);
    Ok(choose(settings, of_system, family, &host, port)?.map(|proxy| proxy.url()))
}

/// What the app has said about its system.
static TOLD: Mutex<Option<Rules>> = Mutex::new(None);

/// For systems that tell only apps about their proxy, as Android does. Holds for the whole process, wherever the
/// settings say [`ProxyMode::System`], and takes effect within seconds. `None` stands for no proxy.
pub fn set_system_proxy(address: Option<&str>, bypass: Vec<String>) {
    *TOLD.lock().unwrap() = address.map(|address| Rules::told(address, bypass));
}

fn of_system() -> Rules {
    let environment = Rules::read(|name| std::env::var(name).ok());
    if !environment.is_empty() {
        return environment;
    }
    TOLD.lock().unwrap().clone().unwrap_or_else(system::rules)
}

fn choose(
    settings: &ProxySettings,
    system: impl FnOnce() -> Rules,
    family: Family,
    host: &str,
    port: u16,
) -> Result<Option<Arc<Proxy>>, String> {
    if settings.mode == ProxyMode::None || is_here(host) || is_listed(&settings.bypass, host, port) {
        return Ok(None);
    }
    if settings.mode == ProxyMode::Manual {
        return Proxy::parse(&settings.url).map(|proxy| Some(Arc::new(proxy)));
    }
    let rules = system();
    if is_listed(&rules.bypass, host, port) {
        return Ok(None);
    }
    let choice = match family {
        Family::Http => rules.http,
        Family::Https => rules.https,
        Family::Ftp => rules.ftp,
    };
    choice.transpose().map_err(|error| format!("the proxy of the system cannot be used: {error}"))
}

/// This computer, which a proxy could only take for itself.
fn is_here(host: &str) -> bool {
    match host.parse::<IpAddr>() {
        Ok(address) => address.is_loopback() || address.is_unspecified(),
        Err(_) => {
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            host == "localhost" || host.ends_with(".localhost")
        }
    }
}

/// What [`ProxySettings::LOCAL`] stands for: the network around, which most proxies do not reach.
fn is_private(host: &str) -> bool {
    match host.parse::<IpAddr>() {
        Ok(address) => !is_public(address),
        Err(_) => {
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            !host.contains('.') || PRIVATE_NAMES.iter().any(|end| host.ends_with(end))
        }
    }
}

fn is_listed(list: &[String], host: &str, port: u16) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let address = host.parse::<IpAddr>().ok();
    list.iter().any(|entry| {
        let entry = entry.trim().to_ascii_lowercase();
        if entry == ProxySettings::LOCAL {
            return is_private(&host);
        }
        let entry = entry.split_once("://").map_or(entry.as_str(), |(_, rest)| rest).trim_end_matches('/');
        // Those of IPv6 have more than one colon, or brackets.
        let (entry, wanted_port) = match entry.rsplit_once(':') {
            Some((name, port)) if !name.contains(':') || name.ends_with(']') => (name, port.parse().ok()),
            _ => (entry, None),
        };
        if wanted_port.is_some_and(|wanted: u16| wanted != port) {
            return false;
        }
        let entry = entry.trim_start_matches('[').trim_end_matches(']');
        if entry == "<local>" {
            return address.is_none() && !host.contains('.');
        }
        if let Some((network, bits)) = entry.split_once('/')
            && let (Ok(network), Ok(bits), Some(address)) = (network.parse(), bits.parse(), address)
        {
            return is_in_network(address, network, bits);
        }
        let name = entry.strip_prefix("*.").or(entry.strip_prefix('.')).unwrap_or(entry);
        match name {
            "" => false,
            name if name.contains('*') => matches(name, &host),
            name => host == name || address.is_none() && host.ends_with(&format!(".{name}")),
        }
    })
}

fn is_in_network(address: IpAddr, network: IpAddr, bits: u32) -> bool {
    match (address.to_canonical(), network) {
        (IpAddr::V4(address), IpAddr::V4(network)) => {
            let mask = u32::MAX.checked_shl(32_u32.saturating_sub(bits)).unwrap_or(0);
            address.to_bits() & mask == network.to_bits() & mask
        }
        (IpAddr::V6(address), IpAddr::V6(network)) => {
            let mask = u128::MAX.checked_shl(128_u32.saturating_sub(bits)).unwrap_or(0);
            address.to_bits() & mask == network.to_bits() & mask
        }
        _ => false,
    }
}

/// `*` stands for anything, as Windows has it.
fn matches(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(mut rest) = parts.next().and_then(|start| text.strip_prefix(start)) else { return false };
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        let Some(found) = rest.find(part) else { return false };
        rest = &rest[found + part.len()..];
    }
    rest.is_empty()
}

/// Checks what somebody has entered.
pub(crate) fn check_settings(settings: &ProxySettings) -> Result<(), String> {
    match settings.mode {
        ProxyMode::Manual => Proxy::parse(&settings.url).map(drop),
        ProxyMode::System | ProxyMode::None => Ok(()),
    }
}

/// `host:port` for all, or `http=host:port;socks=host:port` as Windows writes it.
#[cfg(any(windows, test))]
fn of_windows(is_on: bool, servers: &str, exceptions: &str) -> Rules {
    let mut rules = Rules::default();
    if !is_on {
        return rules;
    }
    for server in servers.split([';', ' ']).filter(|server| !server.is_empty()) {
        let (family, address) = server.split_once('=').unwrap_or(("", server));
        match family.trim().to_ascii_lowercase().as_str() {
            "" => {
                let proxy = Some(choice(address));
                (rules.http, rules.https, rules.ftp) = (proxy.clone(), proxy.clone(), proxy);
            }
            "http" => rules.http = Some(choice(address)),
            "https" => rules.https = Some(choice(address)),
            "ftp" => rules.ftp = Some(choice(address)),
            "socks" => {
                let address = address.rsplit("://").next().unwrap_or(address);
                let proxy = choice(&format!("socks5://{address}"));
                for family in [&mut rules.http, &mut rules.https, &mut rules.ftp] {
                    family.get_or_insert_with(|| proxy.clone());
                }
            }
            _ => {}
        }
    }
    rules.bypass = entries(exceptions);
    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(address: &str) -> String {
        Proxy::parse(address).map_or_else(|error| error, |proxy| proxy.url())
    }

    #[test]
    fn addresses_of_proxies() {
        for (address, usual) in [
            ("proxy.example:3128", "http://proxy.example:3128"),
            ("HTTP://Proxy.example", "http://proxy.example:80"),
            ("https://proxy.example/", "https://proxy.example:443"),
            ("socks5://[::1]", "socks5://[::1]:1080"),
            ("socks5h://me:p%40ss%3A@127.0.0.1:9050", "socks5h://me:p%40ss%3A@127.0.0.1:9050"),
            ("http://a b:c@x.example", "http://a%20b:c@x.example:80"),
            ("socks5://x.example:21", "socks5://x.example:21"),
        ] {
            assert_eq!(url(address), usual);
        }
        for wrong in
            ["", "http://", "://", "ssh://x.example", "socks4://x.example", "x.example/path", "http://x?y"]
        {
            let error = Proxy::parse(wrong).err().unwrap_or_else(|| panic!("{wrong}"));
            assert!(!error.is_empty());
        }
        let error = Proxy::parse("gopher://me:topsecret@x.example").err().unwrap();
        assert!(!error.contains("topsecret"));
    }

    fn manual(bypass: &[&str]) -> ProxySettings {
        ProxySettings {
            mode: ProxyMode::Manual,
            url: "http://proxy.example:1".into(),
            bypass: bypass.iter().map(|entry| entry.to_string()).collect(),
        }
    }

    fn is_direct(settings: &ProxySettings, host: &str, port: u16) -> bool {
        choose(settings, Rules::default, Family::Http, host, port).unwrap().is_none()
    }

    #[test]
    fn the_own_network_needs_a_proxy_only_without_the_entry() {
        for host in ["192.168.1.5", "fd00::1", "nas", "nas.local"] {
            assert!(!is_direct(&manual(&[]), host, 80), "{host}");
        }
        for host in ["localhost", "a.localhost", "127.0.0.1", "::1"] {
            assert!(is_direct(&manual(&[]), host, 80), "{host}");
        }
    }

    #[test]
    fn the_own_network_needs_no_proxy() {
        for host in [
            "localhost",
            "a.localhost",
            "127.0.0.1",
            "::1",
            "192.168.1.5",
            "fd00::1",
            "nas",
            "Nas.local.",
            "x.home.arpa",
        ] {
            assert!(is_direct(&manual(&[ProxySettings::LOCAL]), host, 80), "{host}");
        }
        for host in ["example.org", "notlocal", "1.1.1.1", "2606:4700::1", "local.example"] {
            let settings = manual(&[ProxySettings::LOCAL]);
            assert_eq!(is_direct(&settings, host, 80), host == "notlocal", "{host}");
        }
    }

    #[test]
    fn exceptions() {
        let list = [
            "example.org",
            "*.wild.example",
            ".dot.example",
            "10.1.*",
            "1.2.3.0/24",
            "2001:db8::/32",
            "[2606::5]",
            "port.example:8080",
            "https://url.example/",
            "a*z.example",
        ];
        let settings = manual(&list);
        for host in [
            "example.org",
            "sub.Example.org",
            "wild.example",
            "a.wild.example",
            "dot.example",
            "1.2.3.200",
            "2001:db8:1::2",
            "2606::5",
            "url.example",
            "abcz.example",
        ] {
            assert!(is_direct(&settings, host, 443), "{host}");
        }
        for host in ["notexample.org", "example.org.evil", "1.2.4.1", "2001:db9::1", "a.example"] {
            assert!(!is_direct(&settings, host, 443), "{host}");
        }
        assert!(is_direct(&settings, "port.example", 8080) && !is_direct(&settings, "port.example", 80));
        assert!(is_direct(&manual(&["*"]), "example.org", 80));
        assert!(!is_direct(&manual(&["", " ", "."]), "example.org", 80));
    }

    #[test]
    fn the_environment() {
        let read = |variables: &'static [(&'static str, &'static str)]| {
            Rules::read(move |name| {
                variables.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
            })
        };
        let address = |choice: &Option<Choice>| match choice {
            Some(Ok(proxy)) => proxy.url(),
            Some(Err(_)) => "wrong".to_owned(),
            None => "none".to_owned(),
        };
        let rules = read(&[
            ("http_proxy", "one.example:1"),
            ("HTTP_PROXY", "two.example:2"),
            ("HTTPS_PROXY", "socks5h://three.example"),
            ("no_proxy", "a.example, .b.example"),
        ]);
        assert_eq!(address(&rules.http), "http://one.example:1");
        assert_eq!(address(&rules.https), "socks5h://three.example:1080");
        assert_eq!(address(&rules.ftp), "none");
        assert_eq!(rules.bypass, ["a.example", ".b.example"]);
        let rules =
            read(&[("ALL_PROXY", "socks5://all.example"), ("ftp_proxy", ""), ("https_proxy", "x://y")]);
        assert_eq!(
            (address(&rules.ftp), address(&rules.https)),
            ("socks5://all.example:1080".into(), "wrong".into())
        );
        assert!(read(&[("no_proxy", "x")]).is_empty());

        // Nobody is led around a proxy because its address has a mistake in it.
        let system = ProxySettings::default();
        assert!(choose(&system, || rules.clone(), Family::Https, "example.org", 443).is_err());
        assert!(choose(&system, || rules.clone(), Family::Https, "localhost", 443).unwrap().is_none());
        let none = ProxySettings { mode: ProxyMode::None, ..ProxySettings::default() };
        assert!(choose(&none, || rules.clone(), Family::Ftp, "example.org", 21).unwrap().is_none());
    }

    #[test]
    fn windows() {
        let address = |choice: Option<Choice>| choice.map(|proxy| proxy.map(|proxy| proxy.url()).unwrap());
        let rules = of_windows(true, "proxy.example:8080", "*.corp.example;<local>;10.*");
        assert_eq!(address(rules.http).as_deref(), Some("http://proxy.example:8080"));
        assert_eq!(address(rules.ftp).as_deref(), Some("http://proxy.example:8080"));
        assert!(is_listed(&rules.bypass, "x.corp.example", 80) && is_listed(&rules.bypass, "host", 80));
        let rules = of_windows(true, "http=a.example:1;socks=b.example:2", "");
        assert_eq!(address(rules.http).as_deref(), Some("http://a.example:1"));
        assert_eq!(address(rules.https).as_deref(), Some("socks5://b.example:2"));
        assert!(of_windows(false, "a.example:1", "").is_empty());
    }

    #[test]
    fn what_an_app_tells() {
        let rules = Rules::told("proxy.example:8080", vec!["*.corp.example".into()]);
        let to = |family, host| choose(&ProxySettings::default(), || rules.clone(), family, host, 443);
        for family in [Family::Http, Family::Https, Family::Ftp] {
            let proxy = to(family, "example.org").unwrap().map(|proxy| proxy.url());
            assert_eq!(proxy.as_deref(), Some("http://proxy.example:8080"));
        }
        assert!(to(Family::Https, "files.corp.example").unwrap().is_none());
    }

    #[test]
    fn for_other_programs() {
        let settings = manual(&["direct.example"]);
        assert_eq!(proxy_for(&settings, "https://example.org/a"), Ok(Some("http://proxy.example:1".into())));
        assert_eq!(proxy_for(&settings, "https://direct.example/a"), Ok(None));
        assert_eq!(proxy_for(&settings, "ftp://[::1]/a"), Ok(None));
    }
}
