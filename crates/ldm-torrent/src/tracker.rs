//! Asks trackers for other users.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use ldm_engine::{Request, Route, Transport, is_public};
use tokio::net::UdpSocket;
use tokio::time::timeout;
use url::Url;

use crate::address::{self, is_credible};
use crate::bencode::{self, Value};
use crate::metainfo::{Hash, InfoHash};
use crate::random;
use crate::wire::{compact_v4, compact_v6};
use crate::{CLIENT, USER_AGENT};

const MAX_ANSWER: usize = 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
/// Doubles with every attempt.
const UDP_TIMEOUT: Duration = Duration::from_secs(4);
const UDP_ATTEMPTS: u32 = 3;
const WANTED: u32 = 80;
const UDP_PROTOCOL: u64 = 0x0417_2710_1980;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    None,
    Completed,
    Started,
    Stopped,
}

#[derive(Debug, Clone)]
pub struct Announce {
    pub info_hash: InfoHash,
    pub peer_id: Hash,
    pub port: u16,
    pub uploaded: u64,
    pub downloaded: u64,
    pub left: u64,
    pub event: Event,
    /// Lets a tracker recognise us when our address changes.
    pub key: u32,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub peers: Vec<SocketAddr>,
    pub interval: Option<Duration>,
}

/// The error is fit for the user.
pub async fn announce(
    transport: &Arc<dyn Transport>,
    url: &str,
    announce: &Announce,
) -> Result<Answer, String> {
    let parsed = Url::parse(url).map_err(|_| "its address is not valid")?;
    match parsed.scheme() {
        "udp" => over_udp(&parsed, announce).await,
        _ => over_http(transport, &parsed, announce).await,
    }
}

/// Nothing but trackers answers there. With any other path, a torrent could make us send requests to
/// services on this computer or next to it.
fn is_announce(url: &Url) -> bool {
    url.path() == "/announce" && url.query().is_none()
}

async fn over_http(transport: &Arc<dyn Transport>, url: &Url, announce: &Announce) -> Result<Answer, String> {
    let request = Request {
        url: http_url(url, announce),
        headers: [("User-Agent", USER_AGENT), ("Accept-Encoding", "identity")]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
        route: Route { public_only: !is_announce(url), public_redirects: true, ..Route::default() },
    };
    let exchange = async {
        let response = transport.get(request).await.map_err(|error| error.message)?;
        let (status, teller) = (response.status, response.address.unwrap_or(address::UNKNOWN));
        let body = response.read_all(MAX_ANSWER).await.map_err(|error| error.message)?;
        Ok::<_, String>((status, teller, body))
    };
    let (status, teller, body) =
        timeout(HTTP_TIMEOUT, exchange).await.map_err(|_| "it does not answer")??;
    match parse_answer(&body) {
        Some(answer) => answer.map(|mut answer| {
            answer.peers.retain(|peer| is_credible(*peer, teller));
            answer
        }),
        None if status != 200 => Err(format!("it answered with status {status}")),
        None => Err("its answer makes no sense".into()),
    }
}

fn http_url(url: &Url, announce: &Announce) -> String {
    let escape = |bytes: &[u8]| bytes.iter().map(|byte| format!("%{byte:02X}")).collect::<String>();
    let event = match announce.event {
        Event::None => "",
        Event::Completed => "&event=completed",
        Event::Started => "&event=started",
        Event::Stopped => "&event=stopped",
    };
    let wanted = if announce.event == Event::Stopped { 0 } else { WANTED };
    let query = format!(
        "info_hash={}&peer_id={}&port={}&uploaded={}&downloaded={}&left={}&compact=1&numwant={wanted}&key={:08X}{event}",
        escape(&announce.info_hash.0),
        escape(&announce.peer_id),
        announce.port,
        announce.uploaded,
        announce.downloaded,
        announce.left,
        announce.key,
    );
    let mut address = url.clone();
    address.set_fragment(None);
    // Private trackers put a key into the query.
    let separator = if url.query().is_some() { '&' } else { '?' };
    format!("{address}{separator}{query}")
}

pub fn parse_answer(body: &[u8]) -> Option<Result<Answer, String>> {
    let answer = bencode::parse(body)?;
    if let Some(reason) = answer.text("failure reason") {
        let reason: String = reason.chars().filter(|c| !c.is_control()).take(200).collect();
        return Some(Err(format!("it says \"{}\"", reason.trim())));
    }
    let mut peers = match answer.get("peers") {
        Some(Value::Bytes(compact)) => compact_v4(compact),
        Some(Value::List(list)) => list
            .iter()
            .filter_map(|peer| {
                let peer = peer.dictionary()?;
                let ip: IpAddr = std::str::from_utf8(peer.bytes("ip")?).ok()?.parse().ok()?;
                Some(SocketAddr::new(ip, u16::try_from(peer.integer("port")?).ok()?))
            })
            .collect(),
        _ => Vec::new(),
    };
    peers.extend(compact_v6(answer.bytes("peers6").unwrap_or_default()));
    let seconds = |key| answer.integer(key).and_then(|seconds| u64::try_from(seconds).ok());
    let interval = seconds("interval").max(seconds("min interval"));
    Some(Ok(Answer { peers, interval: interval.map(Duration::from_secs) }))
}

/// IPv4 and IPv6 at once, because a tracker only tells about users with the same kind of address.
async fn over_udp(url: &Url, announce: &Announce) -> Result<Answer, String> {
    let (host, port) = (url.host_str().unwrap_or_default(), url.port().unwrap_or(80));
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let addresses: Vec<SocketAddr> =
        tokio::net::lookup_host((host, port)).await.map_err(|_| "it was not found")?.collect();
    let addresses = reachable(url, addresses);
    if addresses.is_empty() {
        return Err("its address leads into the own network".into());
    }
    let first = |is_v4: bool| addresses.iter().copied().find(|address| address.is_ipv4() == is_v4);
    let ask = async |address: Option<SocketAddr>| match address {
        Some(address) => ask_udp(address, announce).await,
        None => Err("it was not found".to_owned()),
    };
    let (v4, v6) = tokio::join!(ask(first(true)), ask(first(false)));
    match (v4, v6) {
        (Ok(mut answer), Ok(other)) => {
            answer.peers.extend(other.peers);
            Ok(answer)
        }
        (Err(error), Err(_)) if first(true).is_some() => Err(error),
        (Ok(answer), Err(_)) | (Err(_), Ok(answer)) => Ok(answer),
        (Err(_), Err(error)) => Err(error),
    }
}

/// Names may lead into the own network, too.
fn reachable(url: &Url, mut addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    addresses.retain(|address| {
        let ip = address.ip().to_canonical();
        is_public(ip) || (is_announce(url) && !ip.is_multicast() && ip != Ipv4Addr::BROADCAST)
    });
    addresses
}

async fn ask_udp(address: SocketAddr, announce: &Announce) -> Result<Answer, String> {
    let error = |error: io::Error| format!("it cannot be reached: {error}");
    let any: SocketAddr = if address.is_ipv4() { ([0; 4], 0).into() } else { ([0u16; 8], 0).into() };
    let socket = UdpSocket::bind(any).await.map_err(error)?;
    socket.connect(address).await.map_err(error)?;
    let connected = exchange(&socket, 0, |transaction| {
        [&UDP_PROTOCOL.to_be_bytes()[..], &0u32.to_be_bytes(), &transaction].concat()
    })
    .await?;
    let connection: [u8; 8] =
        connected.get(..8).and_then(|id| id.try_into().ok()).ok_or("its answer makes no sense")?;
    let answer = exchange(&socket, 1, |transaction| {
        let event: u32 = match announce.event {
            Event::None => 0,
            Event::Completed => 1,
            Event::Started => 2,
            Event::Stopped => 3,
        };
        let wanted = if announce.event == Event::Stopped { 0 } else { WANTED };
        [
            &connection[..],
            &1u32.to_be_bytes(),
            &transaction,
            &announce.info_hash.0,
            &announce.peer_id,
            &announce.downloaded.to_be_bytes(),
            &announce.left.to_be_bytes(),
            &announce.uploaded.to_be_bytes(),
            &event.to_be_bytes(),
            &[0; 4],
            &announce.key.to_be_bytes(),
            &wanted.to_be_bytes(),
            &announce.port.to_be_bytes(),
        ]
        .concat()
    })
    .await?;
    let mut answer = parse_udp_answer(&answer, address.is_ipv4()).ok_or("its answer makes no sense")?;
    answer.peers.retain(|peer| is_credible(*peer, address.ip()));
    Ok(answer)
}

pub fn parse_udp_answer(answer: &[u8], is_v4: bool) -> Option<Answer> {
    let interval = u32::from_be_bytes(answer.get(..4)?.try_into().ok()?);
    let peers = answer.get(12..).unwrap_or_default();
    let peers = if is_v4 { compact_v4(peers) } else { compact_v6(peers) };
    Some(Answer { peers, interval: Some(Duration::from_secs(interval.into())) })
}

/// Returns what follows the transaction number.
async fn exchange(
    socket: &UdpSocket,
    action: u32,
    request: impl Fn([u8; 4]) -> Vec<u8>,
) -> Result<Vec<u8>, String> {
    let mut buffer = vec![0; 4096];
    for attempt in 0..UDP_ATTEMPTS {
        let transaction = random::bytes::<4>();
        let _ = socket.send(&request(transaction)).await;
        let answer = async {
            loop {
                match socket.recv(&mut buffer).await {
                    Ok(length) if length >= 8 && buffer[4..8] == transaction => return length,
                    Ok(_) => {}
                    // "Port unreachable", which may be over in a moment.
                    Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
                }
            }
        };
        let Ok(length) = timeout(UDP_TIMEOUT * 2u32.pow(attempt), answer).await else { continue };
        let kind = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]);
        if kind == action {
            return Ok(buffer[8..length].to_vec());
        }
        let reason = String::from_utf8_lossy(&buffer[8..length]);
        let reason: String = reason.chars().filter(|c| !c.is_control()).take(200).collect();
        return Err(format!("it says \"{}\"", reason.trim()));
    }
    Err("it does not answer".into())
}

/// The agent and the ID that trackers see name the program, not the user.
pub fn peer_id() -> Hash {
    let digits: String = env!("CARGO_PKG_VERSION")
        .chars()
        .take_while(|&letter| letter != '-')
        .filter(char::is_ascii_digit)
        .chain("0000".chars())
        .take(4)
        .collect();
    let mut id = *b"-LD0000-------------";
    id[3..7].copy_from_slice(digits.as_bytes());
    const LETTERS: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    id[8..]
        .iter_mut()
        .zip(random::bytes::<12>())
        .for_each(|(letter, byte)| *letter = LETTERS[byte as usize % LETTERS.len()]);
    debug_assert!(CLIENT.starts_with("Libre Download Manager"));
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Announce {
        Announce {
            info_hash: InfoHash(*b"\x00\xffabcdefghijklmnopqr"),
            peer_id: *b"-LD0100-abcdefghijkl",
            port: 6881,
            uploaded: 1,
            downloaded: 2,
            left: 3,
            event: Event::Started,
            key: 0xabc,
        }
    }

    #[test]
    fn http_requests_keep_the_key_of_private_trackers() {
        let url = http_url(&Url::parse("https://t.example/x/announce?passkey=a%20b#c").unwrap(), &example());
        assert!(url.starts_with("https://t.example/x/announce?passkey=a%20b&info_hash=%00%FF%61"), "{url}");
        assert!(url.ends_with("&left=3&compact=1&numwant=80&key=00000ABC&event=started"), "{url}");
        assert!(Url::parse(&url).unwrap().as_str().contains("info_hash=%00%FF%61"));
    }

    #[test]
    fn answers() {
        let body = b"d8:intervali900e12:min intervali1000e5:peers6:\x01\x02\x03\x04\x1a\xe1e";
        let answer = parse_answer(body).unwrap().unwrap();
        assert_eq!(answer.peers, ["1.2.3.4:6881".parse().unwrap()]);
        assert_eq!(answer.interval, Some(Duration::from_secs(1000)));
        let old = b"d5:peersld2:ip3:::14:porti5eed2:ip1:x4:porti5eeee";
        assert_eq!(parse_answer(old).unwrap().unwrap().peers, ["[::1]:5".parse().unwrap()]);
        let refused = parse_answer(b"d14:failure reason8:no\nentrye").unwrap().unwrap_err();
        assert_eq!(refused, "it says \"noentry\"");
        assert!(parse_answer(b"<html>").is_none());
    }

    #[test]
    fn only_real_trackers_are_asked_in_the_own_network() {
        let asked = |url: &str, address: &str| {
            !reachable(&Url::parse(url).unwrap(), vec![address.parse().unwrap()]).is_empty()
        };
        for inside in ["127.0.0.1:1", "192.168.1.1:1", "100.64.0.1:1", "[::1]:1", "[::ffff:10.0.0.1]:1"] {
            assert!(asked("udp://t.example/announce", inside));
            for url in ["udp://t.example", "udp://t.example/announce/reboot", "udp://t.example/announce?a=1"]
            {
                assert!(!asked(url, inside), "{url} {inside}");
            }
        }
        assert!(asked("udp://t.example/anything?x=y", "8.8.8.8:1"));
        assert!(!asked("udp://t.example/announce", "239.255.255.250:1900"));
        assert!(!asked("udp://t.example/announce", "255.255.255.255:1"));
    }

    #[test]
    fn the_id_names_the_program() {
        let id = peer_id();
        let version = concat!(env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR"));
        assert!(id.starts_with(b"-LD") && id[7] == b'-' && id.is_ascii());
        assert!(str::from_utf8(&id[3..7]).unwrap().starts_with(version));
        assert_ne!(id, peer_id());
    }
}
