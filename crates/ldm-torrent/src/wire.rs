//! What goes over the connection between two users.

use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::bencode::{self, Dictionary};
use crate::metainfo::{BLOCK, Hash, InfoHash};
use crate::picker::Block;

const PROTOCOL: &[u8; 20] = b"\x13BitTorrent protocol";
pub const HANDSHAKE: usize = 68;
/// Bitfields and lists of peers. Data has a limit of its own.
const MAX_MESSAGE: u32 = 2 * 1024 * 1024;
/// A single peer must not fill the memory with a claim about the size.
pub const MAX_METADATA: usize = 16 * 1024 * 1024;

/// Our numbers for the extensions; the other side has its own.
pub const METADATA: u8 = 1;
pub const PEX: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Handshake {
    pub info_hash: InfoHash,
    pub peer_id: Hash,
    pub has_extensions: bool,
    pub is_fast: bool,
    pub has_dht: bool,
}

impl Handshake {
    pub fn encode(&self) -> [u8; HANDSHAKE] {
        let mut bytes = [0; HANDSHAKE];
        bytes[..20].copy_from_slice(PROTOCOL);
        bytes[25] = u8::from(self.has_extensions) << 4;
        bytes[27] = u8::from(self.is_fast) << 2 | u8::from(self.has_dht);
        bytes[28..48].copy_from_slice(&self.info_hash.0);
        bytes[48..].copy_from_slice(&self.peer_id);
        bytes
    }

    pub fn decode(bytes: &[u8; HANDSHAKE]) -> Option<Self> {
        (bytes[..20] == *PROTOCOL).then(|| Self {
            info_hash: InfoHash(bytes[28..48].try_into().expect("the length fits")),
            peer_id: bytes[48..].try_into().expect("the length fits"),
            has_extensions: bytes[25] & 0x10 != 0,
            is_fast: bytes[27] & 0x04 != 0,
            has_dht: bytes[27] & 0x01 != 0,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    KeepAlive,
    Choke,
    Unchoke,
    Interested,
    NotInterested,
    Have(u32),
    Bitfield(Vec<u8>),
    Request(Request),
    Cancel(Request),
    /// Followed by the data, which the reader does not take in here.
    Piece {
        piece: u32,
        offset: u32,
        length: u32,
    },
    Port(u16),
    HaveAll,
    HaveNone,
    Reject(Request),
    Extended(u8, Vec<u8>),
    /// Hints and whatever else there may be.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub piece: u32,
    pub offset: u32,
    pub length: u32,
}

impl Request {
    pub fn block(self) -> Block {
        Block { piece: self.piece, index: self.offset / BLOCK }
    }
}

impl Message {
    pub fn encode(&self, output: &mut Vec<u8>) {
        let mut write = |id: u8, parts: &[&[u8]]| {
            let length = 1 + parts.iter().map(|part| part.len()).sum::<usize>();
            output.extend((length as u32).to_be_bytes());
            output.push(id);
            parts.iter().for_each(|part| output.extend(*part));
        };
        let numbers = |request: &Request| {
            [request.piece, request.offset, request.length].map(u32::to_be_bytes).concat()
        };
        match self {
            Self::KeepAlive => output.extend([0; 4]),
            Self::Choke => write(0, &[]),
            Self::Unchoke => write(1, &[]),
            Self::Interested => write(2, &[]),
            Self::NotInterested => write(3, &[]),
            Self::Have(piece) => write(4, &[&piece.to_be_bytes()]),
            Self::Bitfield(bits) => write(5, &[bits]),
            Self::Request(request) => write(6, &[&numbers(request)]),
            Self::Piece { piece, offset, length } => {
                output.extend((9 + length).to_be_bytes());
                output.push(7);
                output.extend(piece.to_be_bytes());
                output.extend(offset.to_be_bytes());
            }
            Self::Cancel(request) => write(8, &[&numbers(request)]),
            Self::Port(port) => write(9, &[&port.to_be_bytes()]),
            Self::HaveAll => write(14, &[]),
            Self::HaveNone => write(15, &[]),
            Self::Reject(request) => write(16, &[&numbers(request)]),
            Self::Extended(kind, payload) => write(20, &[&[*kind], payload]),
            Self::Other => {}
        }
    }

    pub async fn read(input: &mut (impl AsyncRead + Unpin)) -> io::Result<Self> {
        let length = input.read_u32().await?;
        if length == 0 {
            return Ok(Self::KeepAlive);
        }
        let id = input.read_u8().await?;
        let length = length - 1;
        if id == 7 {
            let (piece, offset) = (input.read_u32().await?, input.read_u32().await?);
            let length =
                length.checked_sub(8).filter(|length| (1..=BLOCK).contains(length)).ok_or_else(nonsense)?;
            return Ok(Self::Piece { piece, offset, length });
        }
        if length > MAX_MESSAGE {
            return Err(nonsense());
        }
        // Grows with what arrives, not with what is announced.
        let mut payload = Vec::new();
        input.take(u64::from(length)).read_to_end(&mut payload).await?;
        if payload.len() != length as usize {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Self::decode(id, payload).ok_or_else(nonsense)
    }

    fn decode(id: u8, payload: Vec<u8>) -> Option<Self> {
        let number = |at: usize| payload.get(at..at + 4)?.try_into().ok().map(u32::from_be_bytes);
        let request = || {
            (payload.len() == 12).then_some(())?;
            Some(Request { piece: number(0)?, offset: number(4)?, length: number(8)? })
        };
        Some(match (id, payload.len()) {
            (0, 0) => Self::Choke,
            (1, 0) => Self::Unchoke,
            (2, 0) => Self::Interested,
            (3, 0) => Self::NotInterested,
            (4, 4) => Self::Have(number(0)?),
            (5, _) => Self::Bitfield(payload),
            (6, _) => Self::Request(request()?),
            (8, _) => Self::Cancel(request()?),
            (9, 2) => Self::Port(u16::from_be_bytes([payload[0], payload[1]])),
            (14, 0) => Self::HaveAll,
            (15, 0) => Self::HaveNone,
            (16, _) => Self::Reject(request()?),
            (20, 1..) => Self::Extended(payload[0], payload[1..].to_vec()),
            (0..=5 | 14 | 15, _) => return None,
            _ => Self::Other,
        })
    }
}

fn nonsense() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "not the protocol")
}

/// What somebody says about their program in the first message of the extensions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Introduction {
    pub client: String,
    /// The numbers that they want to see, 0 if they cannot do it.
    pub metadata: u8,
    pub pex: u8,
    pub metadata_size: Option<usize>,
    /// Where they can be reached, if they called us.
    pub port: Option<u16>,
    /// How many requests they keep.
    pub requests: Option<usize>,
}

impl Introduction {
    pub fn decode(payload: &[u8]) -> Option<Self> {
        let message = bencode::parse(payload)?;
        let extensions = message.dictionary("m");
        let number =
            |name| extensions.and_then(|m| m.integer(name)).and_then(|id| u8::try_from(id).ok()).unwrap_or(0);
        let size = |name| message.integer(name).and_then(|value| usize::try_from(value).ok());
        Some(Self {
            client: clean(message.bytes("v").unwrap_or_default()),
            metadata: number("ut_metadata"),
            pex: number("ut_pex"),
            metadata_size: size("metadata_size").filter(|size| (1..=MAX_METADATA).contains(size)),
            port: message.integer("p").and_then(|port| u16::try_from(port).ok()).filter(|port| *port != 0),
            requests: size("reqq").filter(|requests| *requests > 0),
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut extensions = Dictionary::default().with("ut_metadata", i64::from(self.metadata));
        if self.pex != 0 {
            extensions = extensions.with("ut_pex", i64::from(self.pex));
        }
        let mut message = Dictionary::default().with("m", extensions).with("v", self.client.as_str());
        for (name, value) in [
            ("metadata_size", self.metadata_size),
            ("p", self.port.map(usize::from)),
            ("reqq", self.requests),
        ] {
            if let Some(value) = value {
                message = message.with(name, value as i64);
            }
        }
        message.encode()
    }
}

/// Names come from strangers and are shown in a list.
fn clean(name: &[u8]) -> String {
    const LONGEST: usize = 40;
    let name = String::from_utf8_lossy(name);
    name.chars().filter(|c| !c.is_control()).take(LONGEST).collect::<String>().trim().to_owned()
}

/// Programs without extensions still put their name into their ID, such as `-TR4060-…`.
pub fn client_from_id(id: &Hash) -> String {
    let is_common = id[0] == b'-' && id[7] == b'-' && id[1..7].iter().all(u8::is_ascii_alphanumeric);
    if !is_common {
        return String::new();
    }
    let name = match &id[1..3] {
        b"AZ" => "Vuze",
        b"BC" => "BitComet",
        b"BI" => "BiglyBT",
        b"DE" => "Deluge",
        b"LD" => "Libre Download Manager",
        b"LT" | b"lt" => "libtorrent",
        b"TR" => "Transmission",
        b"UT" => "µTorrent",
        b"WW" => "WebTorrent",
        b"qB" => "qBittorrent",
        b"rQ" => "rqbit",
        other => return String::from_utf8_lossy(other).into_owned(),
    };
    name.to_owned()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Metadata<'a> {
    Request(u32),
    Data { piece: u32, data: &'a [u8] },
    Reject,
}

impl<'a> Metadata<'a> {
    pub fn decode(payload: &'a [u8]) -> Option<Self> {
        let (message, length) = bencode::parse_prefix(payload)?;
        let piece = u32::try_from(message.integer("piece")?).ok()?;
        Some(match message.integer("msg_type")? {
            0 => Self::Request(piece),
            1 => Self::Data { piece, data: &payload[length..] },
            _ => Self::Reject,
        })
    }

    pub fn encode(&self, total: usize) -> Vec<u8> {
        let message = |kind: i64, piece: u32| {
            Dictionary::default().with("msg_type", kind).with("piece", i64::from(piece))
        };
        match self {
            Self::Request(piece) => message(0, *piece).encode(),
            Self::Data { piece, data } => {
                [&message(1, *piece).with("total_size", total as i64).encode()[..], data].concat()
            }
            Self::Reject => message(2, 0).encode(),
        }
    }
}

/// The addresses in a list of other users.
pub fn pex_peers(payload: &[u8]) -> Vec<SocketAddr> {
    let Some(message) = bencode::parse(payload) else { return Vec::new() };
    let mut peers = compact_v4(message.bytes("added").unwrap_or_default());
    peers.extend(compact_v6(message.bytes("added6").unwrap_or_default()));
    peers
}

pub fn pex_message(added: &[SocketAddr], dropped: &[SocketAddr]) -> Vec<u8> {
    let split = |peers: &[SocketAddr]| {
        let (v4, v6): (Vec<SocketAddr>, Vec<SocketAddr>) = peers.iter().partition(|peer| peer.is_ipv4());
        (compact(&v4), compact(&v6))
    };
    let ((added4, added6), (dropped4, dropped6)) = (split(added), split(dropped));
    let flags = vec![0; added4.len() / 6];
    let flags6 = vec![0; added6.len() / 18];
    Dictionary::default()
        .with("added", &added4[..])
        .with("added.f", &flags[..])
        .with("added6", &added6[..])
        .with("added6.f", &flags6[..])
        .with("dropped", &dropped4[..])
        .with("dropped6", &dropped6[..])
        .encode()
}

pub fn compact(peers: &[SocketAddr]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for peer in peers {
        match peer {
            SocketAddr::V4(peer) => bytes.extend(peer.ip().octets()),
            SocketAddr::V6(peer) => bytes.extend(peer.ip().octets()),
        }
        bytes.extend(peer.port().to_be_bytes());
    }
    bytes
}

pub fn compact_v4(bytes: &[u8]) -> Vec<SocketAddr> {
    let peer = |bytes: &[u8]| {
        let ip = Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]);
        SocketAddr::from((ip, u16::from_be_bytes([bytes[4], bytes[5]])))
    };
    bytes.chunks_exact(6).map(peer).collect()
}

pub fn compact_v6(bytes: &[u8]) -> Vec<SocketAddr> {
    let peer = |bytes: &[u8]| {
        let ip = Ipv6Addr::from(<[u8; 16]>::try_from(&bytes[..16]).expect("the length fits"));
        SocketAddr::from((ip, u16::from_be_bytes([bytes[16], bytes[17]])))
    };
    bytes.chunks_exact(18).map(peer).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(mut bytes: &[u8]) -> io::Result<Message> {
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        runtime.block_on(Message::read(&mut bytes))
    }

    #[test]
    fn messages_round_trip() {
        let request = Request { piece: 1, offset: 16384, length: 16384 };
        for message in [
            Message::KeepAlive,
            Message::Choke,
            Message::Unchoke,
            Message::Interested,
            Message::NotInterested,
            Message::Have(7),
            Message::Bitfield(vec![1, 2, 3]),
            Message::Request(request),
            Message::Cancel(request),
            Message::Piece { piece: 1, offset: 2, length: 3 },
            Message::Port(6881),
            Message::HaveAll,
            Message::HaveNone,
            Message::Reject(request),
            Message::Extended(3, vec![9]),
        ] {
            let mut bytes = Vec::new();
            message.encode(&mut bytes);
            assert_eq!(decode(&bytes).unwrap(), message);
        }
        assert_eq!(decode(&[0, 0, 0, 1, 99]).unwrap(), Message::Other);
    }

    #[test]
    fn nonsense_is_refused() {
        for bytes in [
            &[0xff, 0xff, 0xff, 0xff, 5][..],
            &[0, 0, 0, 2, 4, 1],
            &[0, 0, 0, 2, 0, 1],
            &[0, 0, 0, 8, 7, 0, 0, 0, 1, 0, 0, 0],
            &[0, 1, 0, 0, 7, 0, 0, 0, 1, 0, 0, 0, 1],
            &[0, 0, 0, 13, 6, 0],
            &[0, 0, 0, 1, 20],
            b"GET / HTTP/1.1",
        ] {
            let decoded = decode(bytes);
            assert!(decoded.is_err() || decoded.as_ref().unwrap() == &Message::Other, "{decoded:?}");
        }
    }

    #[test]
    fn handshakes_round_trip() {
        let handshake = Handshake {
            info_hash: InfoHash([1; 20]),
            peer_id: *b"-TR4060-abcdefghijkl",
            has_extensions: true,
            is_fast: true,
            has_dht: false,
        };
        assert_eq!(Handshake::decode(&handshake.encode()), Some(handshake));
        assert_eq!(Handshake::decode(&[0; HANDSHAKE]), None);
        assert_eq!(client_from_id(&handshake.peer_id), "Transmission");
        assert_eq!(client_from_id(&[0xff; 20]), "");
    }

    #[test]
    fn introductions_round_trip() {
        let introduction = Introduction {
            client: "Test 1".into(),
            metadata: 1,
            pex: 2,
            metadata_size: Some(100),
            port: Some(6881),
            requests: Some(250),
        };
        assert_eq!(Introduction::decode(&introduction.encode()), Some(introduction));
        let hostile = b"d1:md11:ut_metadatai999ee13:metadata_sizei99999999999e1:pi0e1:v9:a\x1b[31mb\nce";
        let read = Introduction::decode(hostile).unwrap();
        assert_eq!((read.metadata, read.metadata_size, read.port), (0, None, None));
        assert_eq!(read.client, "a[31mbc");
    }

    #[test]
    fn metadata_and_peers_round_trip() {
        let data = Metadata::Data { piece: 2, data: b"xyz" };
        assert_eq!(Metadata::decode(&data.encode(9)), Some(data));
        assert_eq!(Metadata::decode(&Metadata::Request(3).encode(0)), Some(Metadata::Request(3)));
        let peers = ["1.2.3.4:5".parse().unwrap(), "[::1]:6".parse().unwrap()];
        assert_eq!(pex_peers(&pex_message(&peers, &[])), peers);
        assert!(pex_peers(b"nonsense").is_empty());
    }
}
