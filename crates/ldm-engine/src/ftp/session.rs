//! A login at a server, ready to ask for files.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use rustls::ClientConfig;
use tokio::time::timeout;

use super::control::{Control, Reply};
use crate::net::{BoxedStream, Family, Network, Target, Way, io_text, permanent, transient};
use crate::transport::{Route, TransportError};

pub(super) const ANONYMOUS: &[u8] = b"anonymous";
/// Until the other way to get a connection for data is tried.
const DATA_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Encryption {
    None,
    /// The connection begins in the clear, and turns to encryption before the login.
    Explicit,
    Implicit,
}

/// Where to log in, and as whom. No `Debug`, because of the password.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Place {
    pub host: String,
    pub port: u16,
    pub encryption: Encryption,
    pub username: Vec<u8>,
    pub password: Vec<u8>,
}

pub(super) enum Failure {
    /// There is no connection, or none any more.
    Lost(TransportError),
    /// The server cannot do it now. Fit for the user, like the next one.
    Busy(String),
    Login(String),
    /// The file is not there, or not for us. The session is still good.
    Missing(Box<Session>, Reply),
}

impl Failure {
    pub fn busy(reply: &Reply) -> Self {
        Self::Busy(reply.describe())
    }
}

impl From<TransportError> for Failure {
    fn from(error: TransportError) -> Self {
        Self::Lost(error)
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Lost(match error.kind() {
            io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput => permanent(error.to_string()),
            io::ErrorKind::TimedOut => transient("the server does not respond"),
            io::ErrorKind::UnexpectedEof => transient("the server has closed the connection"),
            _ => transient(format!("connection lost: {}", io_text(&error))),
        })
    }
}

/// What the server says about a file.
#[derive(Clone, Default)]
pub(super) struct Facts {
    pub size: Option<u64>,
    /// In the form of HTTP.
    pub modified: Option<String>,
}

pub(super) enum Found {
    /// One of the names is right.
    File(usize, Facts),
    Nothing,
    /// The server does not tell.
    Unknown,
}

pub(super) struct Session {
    pub control: Control,
    pub way: Way,
    pub place: Place,
    /// Of the network settings when it was opened.
    pub generation: u64,
    encryption: Option<Arc<ClientConfig>>,
    knows_utf8: Option<bool>,
    begins_at_top: Option<bool>,
    uses_old_ports: bool,
}

impl Session {
    /// `is_proven` if this login has worked before.
    pub async fn open(
        network: &Network,
        place: &Place,
        route: &Route,
        generation: u64,
        is_proven: bool,
    ) -> Result<Self, Failure> {
        let Place { host, port, encryption, .. } = place;
        let target = Target { family: Family::Ftp, host, port: *port };
        let opened = network.open(target, route, false).await?;
        let config = match encryption {
            Encryption::None => None,
            _ => Some(network.tls_config_of_its_own().await?),
        };
        let mut stream = opened.stream;
        if let (Encryption::Implicit, Some(config)) = (encryption, &config) {
            stream = network.encrypt(stream, host, config.clone()).await?;
        }
        let mut control = Control::new(stream);
        let greeting = loop {
            let reply = control.reply().await?;
            if reply.code != 120 {
                break reply;
            }
        };
        match greeting.code {
            200..300 => {}
            400..500 => return Err(Failure::busy(&greeting)),
            _ if is_crowded(&greeting) => return Err(Failure::busy(&greeting)),
            _ => return Err(permanent(greeting.describe()).into()),
        }
        if let (Encryption::Explicit, Some(config)) = (encryption, &config) {
            if !control.ask("AUTH", b"TLS").await?.is_positive() {
                return Err(permanent("the server offers no secure connection").into());
            }
            let stream = network.encrypt(control.into_stream()?, host, config.clone()).await?;
            control = Control::new(stream);
        }
        log_in(&mut control, place, is_proven).await?;
        if config.is_some() {
            control.ask("PBSZ", b"0").await?;
            if !control.ask("PROT", b"P").await?.is_positive() {
                return Err(permanent("the server sends its files without encryption").into());
            }
        }
        let binary = control.ask("TYPE", b"I").await?;
        if !binary.is_positive() {
            return Err(permanent(binary.describe()).into());
        }
        Ok(Self {
            control,
            way: opened.way,
            place: place.clone(),
            generation,
            encryption: config,
            knows_utf8: None,
            begins_at_top: None,
            uses_old_ports: false,
        })
    }

    pub async fn knows_utf8(&mut self) -> Result<bool, Failure> {
        if let Some(known) = self.knows_utf8 {
            return Ok(known);
        }
        let features = self.control.ask("FEAT", b"").await?;
        let knows = features.is_positive()
            && features.lines.iter().any(|feature| feature.trim().eq_ignore_ascii_case("UTF8"));
        if knows {
            // Most do it anyway, and some only after that. The answer changes nothing.
            self.control.ask("OPTS", b"UTF8 ON").await?;
        }
        Ok(*self.knows_utf8.insert(knows))
    }

    /// Whether the folder in which the login begins is the top one.
    pub async fn begins_at_top(&mut self) -> Result<bool, Failure> {
        if let Some(known) = self.begins_at_top {
            return Ok(known);
        }
        let reply = self.control.ask("PWD", b"").await?;
        let folder = reply.text().split('"').nth(1).filter(|_| reply.is_positive());
        Ok(*self.begins_at_top.insert(folder.is_none_or(|folder| folder == "/")))
    }

    pub async fn find(&mut self, names: &[Vec<u8>]) -> Result<Found, Failure> {
        for (index, name) in names.iter().enumerate() {
            let reply = self.control.ask("SIZE", name).await?;
            let size = first_number(reply.text()).filter(|_| reply.code == 213);
            match reply.code {
                _ if size.is_some() => {}
                421 => return Err(Failure::busy(&reply)),
                550 => continue,
                _ => return Ok(Found::Unknown),
            }
            let reply = self.control.ask("MDTM", name).await?;
            let modified = (reply.code == 213).then_some(reply.text()).and_then(http_date);
            return Ok(Found::File(index, Facts { size, modified }));
        }
        Ok(Found::Nothing)
    }

    /// A connection for one file, always to the server that the commands go to: the address in the answer
    /// to `PASV` is often wrong, and must not lead anywhere else.
    pub async fn open_data(&mut self, network: &Network) -> Result<BoxedStream, Failure> {
        if !self.uses_old_ports {
            let reply = self.control.ask("EPSV", b"").await?;
            if reply.code == 421 {
                return Err(Failure::busy(&reply));
            }
            if let Some(port) = extended_port(reply.text()).filter(|_| reply.code == 229)
                && let Ok(Ok(stream)) = timeout(DATA_TIMEOUT, network.open_beside(&self.way, port)).await
            {
                return Ok(stream);
            }
            self.uses_old_ports = true;
        }
        let reply = self.control.ask("PASV", b"").await?;
        match passive_port(reply.text()).filter(|_| reply.code == 227) {
            Some(port) => Ok(network.open_beside(&self.way, port).await?),
            None if (400..500).contains(&reply.code) => Err(Failure::busy(&reply)),
            None => Err(permanent("the server offers no connection for its files").into()),
        }
    }

    pub async fn encrypt_data(
        &mut self,
        network: &Network,
        data: BoxedStream,
    ) -> Result<BoxedStream, Failure> {
        match &self.encryption {
            Some(config) => Ok(network.encrypt(data, &self.place.host, config.clone()).await?),
            None => Ok(data),
        }
    }
}

async fn log_in(control: &mut Control, place: &Place, is_proven: bool) -> Result<(), Failure> {
    let mut reply = control.ask("USER", &place.username).await?;
    if reply.code == 331 {
        reply = control.ask("PASS", &place.password).await?;
    }
    let code = reply.code;
    match code {
        200..300 => Ok(()),
        _ if is_proven || (400..500).contains(&code) || is_crowded(&reply) => {
            Err(Failure::Busy(format!("the server does not allow more connections right now ({code})")))
        }
        332 => Err(Failure::Login(format!("the server wants more than a name and a password ({code})"))),
        _ if place.username == ANONYMOUS => {
            Err(Failure::Login(format!("the server wants a name and a password ({code})")))
        }
        _ => Err(Failure::Login(format!("the server refuses the name or password ({code})"))),
    }
}

/// Some servers refuse the login when there are too many already.
fn is_crowded(reply: &Reply) -> bool {
    let text = reply.lines.concat().to_ascii_lowercase();
    ["too many", "maximum", "limit", "connections", "already logged", "try again", "busy"]
        .iter()
        .any(|sign| text.contains(sign))
}

fn first_number(text: &str) -> Option<u64> {
    text.split_whitespace().next()?.parse().ok()
}

/// `Entering Extended Passive Mode (|||6446|)`
fn extended_port(text: &str) -> Option<u16> {
    let inside = text.rsplit_once('(')?.1.split(')').next()?;
    let separator = inside.chars().next()?;
    inside.split(separator).nth(3)?.parse().ok().filter(|&port| port > 0)
}

/// `Entering Passive Mode (192,168,1,2,19,137)`, with or without the brackets.
fn passive_port(text: &str) -> Option<u16> {
    let is_part = |c: char| c.is_ascii_digit() || c == ',';
    let numbers = text.split(|c| !is_part(c)).find(|part| part.matches(',').count() == 5)?;
    let mut numbers = numbers.split(',').skip(4).map(str::parse::<u8>);
    let (high, low) = (numbers.next()?.ok()?, numbers.next()?.ok()?);
    Some(u16::from_be_bytes([high, low])).filter(|&port| port > 0)
}

/// `20240131120000.123` in the form of `Last-Modified`.
fn http_date(time: &str) -> Option<String> {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let digits = time.trim().split('.').next().filter(|digits| digits.len() == 14)?;
    let number = |from: usize, to: usize| digits.get(from..to)?.parse::<u32>().ok();
    let (year, month, day) = (number(0, 4)?, number(4, 6)?, number(6, 8)?);
    let (hour, minute, second) = (number(8, 10)?, number(10, 12)?, number(12, 14)?);
    let name = MONTHS.get(month.checked_sub(1)? as usize)?;
    // Days since 1970, after Howard Hinnant. March is the first month here.
    let years = i64::from(if month <= 2 { year.checked_sub(1)? } else { year });
    let days = (153 * ((i64::from(month) + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    let days = years * 365 + years / 4 - years / 100 + years / 400 + days - 719_468;
    let weekday = DAYS[days.rem_euclid(7) as usize];
    Some(format!("{weekday}, {day:02} {name} {year} {hour:02}:{minute:02}:{second:02} GMT"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports() {
        assert_eq!(extended_port("Entering Extended Passive Mode (|||6446|)"), Some(6446));
        assert_eq!(extended_port("ok (!!!65535!)."), Some(65535));
        assert_eq!(extended_port("Entering (no) Mode (|||0|)"), None);
        assert_eq!(extended_port("nothing"), None);
        assert_eq!(passive_port("Entering Passive Mode (192,168,1,2,19,137)."), Some(5001));
        assert_eq!(passive_port("=127,0,0,1,4,1"), Some(1025));
        for wrong in ["", "(1,2,3)", "(1,2,3,4,256,1)", "(0,0,0,0,0,0)"] {
            assert_eq!(passive_port(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn times() {
        assert_eq!(http_date("19941106084937").as_deref(), Some("Sun, 06 Nov 1994 08:49:37 GMT"));
        assert_eq!(http_date("20240229000000.5").as_deref(), Some("Thu, 29 Feb 2024 00:00:00 GMT"));
        assert_eq!(http_date("19700101000000").as_deref(), Some("Thu, 01 Jan 1970 00:00:00 GMT"));
        for wrong in ["", "2024", "20241301000000", "20240031ab0000", "ääääääää"] {
            assert_eq!(http_date(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn full_servers() {
        let is_crowded = |text: &str| is_crowded(&Reply { code: 530, lines: vec![text.to_owned()] });
        assert!(is_crowded("Sorry, the maximum number of clients (5) for this user are already connected."));
        assert!(!is_crowded("Login incorrect."));
    }
}
