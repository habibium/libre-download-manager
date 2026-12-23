//! Finds users in the same network (BEP 14).

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Mutex;
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

use crate::address::is_local;
use crate::metainfo::InfoHash;
use crate::random;

const GROUP: Ipv4Addr = Ipv4Addr::new(239, 192, 152, 143);
const PORT: u16 = 6771;
/// Between two calls for the same torrent.
pub const INTERVAL: Duration = Duration::from_secs(5 * 60);

type Found = mpsc::Sender<Vec<SocketAddr>>;

pub struct LocalPeers {
    socket: UdpSocket,
    /// Recognises our own calls.
    cookie: String,
    interested: Mutex<Vec<(InfoHash, Found)>>,
}

impl LocalPeers {
    pub fn new() -> io::Result<Self> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        // Other programs listen there as well.
        socket.set_reuse_address(true)?;
        #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
        socket.set_reuse_port(true)?;
        socket.set_nonblocking(true)?;
        socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())?;
        socket.join_multicast_v4(&GROUP, &Ipv4Addr::UNSPECIFIED)?;
        socket.set_multicast_ttl_v4(1)?;
        Ok(Self {
            socket: UdpSocket::from_std(socket.into())?,
            cookie: random::bytes::<4>().iter().map(|byte| format!("{byte:02x}")).collect(),
            interested: Mutex::default(),
        })
    }

    /// Listens until dropped.
    pub async fn listen(&self) {
        let mut buffer = vec![0; 1500];
        loop {
            let Ok((length, from)) = self.socket.recv_from(&mut buffer).await else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            let Some((port, hashes)) = parse(&buffer[..length], &self.cookie) else { continue };
            if !is_local(from.ip()) {
                continue;
            }
            let peer = SocketAddr::new(from.ip(), port);
            for (hash, found) in self.interested.lock().unwrap().iter() {
                if hashes.contains(hash) {
                    let _ = found.try_send(vec![peer]);
                }
            }
        }
    }

    pub fn follow(&self, hash: InfoHash, found: Found) {
        let mut interested = self.interested.lock().unwrap();
        interested.retain(|(_, found)| !found.is_closed());
        interested.push((hash, found));
    }

    pub async fn call(&self, hash: InfoHash, port: u16) {
        let message = format!(
            "BT-SEARCH * HTTP/1.1\r\nHost: {GROUP}:{PORT}\r\nPort: {port}\r\nInfohash: {hash}\r\ncookie: {}\r\n\r\n\r\n",
            self.cookie
        );
        let _ = self.socket.send_to(message.as_bytes(), SocketAddrV4::new(GROUP, PORT)).await;
    }
}

pub fn parse(packet: &[u8], own_cookie: &str) -> Option<(u16, Vec<InfoHash>)> {
    let text = std::str::from_utf8(packet).ok()?;
    let mut lines = text.split("\r\n");
    lines.next().filter(|line| line.starts_with("BT-SEARCH * HTTP/1."))?;
    let (mut port, mut hashes) = (None, Vec::new());
    for (name, value) in lines.filter_map(|line| line.split_once(':')) {
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "port" => port = value.parse::<u16>().ok().filter(|port| *port != 0),
            "infohash" => hashes.extend(info_hash(value)),
            "cookie" if value == own_cookie => return None,
            _ => {}
        }
    }
    Some((port?, hashes))
}

fn info_hash(text: &str) -> Option<InfoHash> {
    let bytes = text.as_bytes();
    let byte = |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok();
    let hash: Option<Vec<u8>> = bytes.chunks(2).map(byte).collect();
    hash.filter(|_| bytes.len() == 40)?.try_into().ok().map(InfoHash)
}

/// Without an address in a private network there is nobody to find.
pub fn has_neighbours() -> bool {
    // Choosing the route sends nothing.
    let address = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| socket.connect((GROUP, PORT)).and_then(|()| socket.local_addr()));
    address.is_ok_and(|address| match address.ip() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
        IpAddr::V6(_) => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_read() {
        let hash = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
        let call = |extra: &str| {
            format!(
                "BT-SEARCH * HTTP/1.1\r\nHost: 239.192.152.143:6771\r\nPort: 6881\r\nInfohash: {hash}\r\n{extra}\r\n\r\n"
            )
        };
        let (port, hashes) = parse(call("cookie: other\r\n").as_bytes(), "own").unwrap();
        assert_eq!((port, hashes[0].to_string().as_str()), (6881, hash));
        assert!(parse(call("cookie: own\r\n").as_bytes(), "own").is_none());
        assert!(parse(b"M-SEARCH * HTTP/1.1\r\n\r\n", "own").is_none());
        assert!(info_hash("xyz").is_none());
        assert!(info_hash(&"ä".repeat(20)).is_none());
    }
}
