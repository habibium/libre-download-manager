//! The content of a `.torrent` file.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;

use ldm_engine::types::TorrentFile;
use ldm_engine::{MagnetFacts, TorrentFacts};
use sha1::{Digest, Sha1};
use url::Url;

use crate::address::{self, is_credible};
use crate::bencode::{self, Dictionary, Value};

pub const BLOCK: u32 = 16 * 1024;
/// Larger ones are not in use, and a piece is what gets lost when somebody sends nonsense.
const MAX_PIECE_LENGTH: i64 = 256 * 1024 * 1024;
const MAX_TOTAL: u64 = 1 << 50;
const MAX_TRACKERS: usize = 64;
const MAX_WEB_SEEDS: usize = 16;

pub type Hash = [u8; 20];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InfoHash(pub Hash);

impl fmt::Display for InfoHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Metainfo {
    pub info_hash: InfoHash,
    /// Of the file or folder. From a stranger, like everything in here.
    pub name: String,
    pub is_file: bool,
    pub piece_length: u32,
    hashes: Vec<u8>,
    /// They follow each other without gaps.
    pub files: Vec<File>,
    pub total: u64,
    pub is_private: bool,
    /// Tried in this order within a tier.
    pub trackers: Vec<Vec<String>>,
    pub web_seeds: Vec<String>,
    /// What the info hash covers and others may ask for.
    pub info: Arc<[u8]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: Vec<String>,
    pub start: u64,
    pub length: u64,
    /// Only zeros, so that the next file starts with a piece. Never on disk.
    pub is_padding: bool,
}

impl File {
    pub fn end(&self) -> u64 {
        self.start + self.length
    }
}

impl Metainfo {
    pub fn parse(content: &[u8]) -> Result<Self, String> {
        let damaged = || "this is not a valid torrent file".to_owned();
        let outer = bencode::parse(content).ok_or_else(damaged)?;
        let info = bencode::raw_entry(content, "info").ok_or_else(damaged)?;
        let trackers = trackers(&outer);
        let web_seeds = match outer.get("url-list") {
            Some(Value::Bytes(one)) => vec![*one],
            Some(Value::List(list)) => list.iter().filter_map(Value::bytes).collect(),
            _ => Vec::new(),
        };
        let web_seeds = web_seeds
            .into_iter()
            .map(|url| String::from_utf8_lossy(url).into_owned())
            .filter(|url| Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https")))
            .take(MAX_WEB_SEEDS)
            .collect();
        Self::from_info(info, trackers, web_seeds)
    }

    pub fn from_info(
        info: &[u8],
        trackers: Vec<Vec<String>>,
        web_seeds: Vec<String>,
    ) -> Result<Self, String> {
        let damaged = || "this is not a valid torrent file".to_owned();
        let (parsed, length) = bencode::parse_prefix(info).ok_or_else(damaged)?;
        if length != info.len() {
            return Err(damaged());
        }
        let Some(hashes) = parsed.bytes("pieces") else {
            return Err(match parsed.integer("meta version") {
                Some(2..) => {
                    "this torrent only has version 2 of the format, which is not supported yet".into()
                }
                _ => damaged(),
            });
        };
        let piece_length =
            parsed.integer("piece length").filter(|length| (1..=MAX_PIECE_LENGTH).contains(length));
        let piece_length = piece_length.ok_or_else(damaged)? as u32;
        let name = text(&parsed, "name").unwrap_or_default();
        let (files, is_file) = match parsed.list("files") {
            Some(list) => (files(list).ok_or_else(damaged)?, false),
            None => {
                let length = parsed.integer("length").and_then(|length| u64::try_from(length).ok());
                let length = length.filter(|length| *length <= MAX_TOTAL).ok_or_else(damaged)?;
                (vec![File { path: vec![name.clone()], start: 0, length, is_padding: false }], true)
            }
        };
        let total = files.last().map_or(0, File::end);
        if total == 0 || files.iter().all(|file| file.is_padding) {
            return Err("this torrent holds no files".into());
        }
        if hashes.len() as u64 != total.div_ceil(u64::from(piece_length)) * 20 {
            return Err(damaged());
        }
        Ok(Self {
            info_hash: InfoHash(Sha1::digest(info).into()),
            name,
            is_file,
            piece_length,
            hashes: hashes.to_vec(),
            files,
            total,
            is_private: parsed.integer("private") == Some(1),
            trackers,
            web_seeds,
            info: info.into(),
        })
    }

    pub fn pieces(&self) -> u32 {
        (self.hashes.len() / 20) as u32
    }

    pub fn hash(&self, piece: u32) -> &[u8] {
        &self.hashes[piece as usize * 20..][..20]
    }

    pub fn piece_start(&self, piece: u32) -> u64 {
        u64::from(piece) * u64::from(self.piece_length)
    }

    pub fn piece_size(&self, piece: u32) -> u32 {
        (self.total - self.piece_start(piece)).min(u64::from(self.piece_length)) as u32
    }

    pub fn blocks(&self, piece: u32) -> u32 {
        self.piece_size(piece).div_ceil(BLOCK)
    }

    pub fn block_size(&self, piece: u32, block: u32) -> u32 {
        (self.piece_size(piece) - block * BLOCK).min(BLOCK)
    }

    /// Those that hold a part of the file.
    pub fn pieces_of(&self, file: &File) -> std::ops::Range<u32> {
        if file.length == 0 {
            return 0..0;
        }
        let length = u64::from(self.piece_length);
        (file.start / length) as u32..file.end().div_ceil(length) as u32
    }

    /// The files that overlap `start..end`, with their positions.
    pub fn files_in(&self, start: u64, end: u64) -> impl Iterator<Item = (usize, &File)> {
        let first = self.files.partition_point(|file| file.end() <= start);
        self.files
            .iter()
            .enumerate()
            .skip(first)
            .take_while(move |(_, file)| file.start < end)
            .filter(|(_, file)| file.length > 0)
    }

    pub fn facts(&self) -> TorrentFacts {
        TorrentFacts {
            info_hash: self.info_hash.to_string(),
            name: self.name.clone(),
            is_file: self.is_file,
            files: self
                .files
                .iter()
                .enumerate()
                .filter(|(_, file)| !file.is_padding)
                .map(|(index, file)| TorrentFile {
                    index: index as u32,
                    path: file.path.join("/"),
                    size: file.length,
                    downloaded: 0,
                    selected: true,
                })
                .collect(),
            trackers: self.trackers.iter().flatten().cloned().collect(),
            piece_length: self.piece_length,
            pieces: self.pieces(),
            is_private: self.is_private,
        }
    }
}

/// A `.torrent` file around `info`, as a magnet link has none.
pub fn wrap(info: &[u8], trackers: &[String]) -> Vec<u8> {
    let mut output = b"d".to_vec();
    if !trackers.is_empty() {
        let tiers = trackers.iter().map(|url| Value::List(vec![url.as_str().into()])).collect();
        let list = Dictionary::default().with("announce-list", Value::List(tiers)).encode();
        output.extend(&list[1..list.len() - 1]);
    }
    output.extend(b"4:info");
    output.extend(info);
    output.push(b'e');
    output
}

fn files(list: &[Value<'_>]) -> Option<Vec<File>> {
    let mut start = 0u64;
    list.iter()
        .map(|entry| {
            let entry = entry.dictionary()?;
            let length = u64::try_from(entry.integer("length")?).ok()?;
            let path = entry.list("path.utf-8").or_else(|| entry.list("path"))?;
            let path: Option<Vec<String>> = path
                .iter()
                .map(|part| part.bytes().map(|part| String::from_utf8_lossy(part).into_owned()))
                .collect();
            let file = File {
                path: path.filter(|path| !path.is_empty())?,
                start,
                length,
                is_padding: entry.bytes("attr").is_some_and(|flags| flags.contains(&b'p')),
            };
            start = start.checked_add(length).filter(|end| *end <= MAX_TOTAL)?;
            Some(file)
        })
        .collect()
}

fn text(dictionary: &Dictionary<'_>, key: &str) -> Option<String> {
    dictionary.text(&format!("{key}.utf-8")).or_else(|| dictionary.text(key))
}

fn trackers(outer: &Dictionary<'_>) -> Vec<Vec<String>> {
    let tiers = outer.list("announce-list").unwrap_or_default();
    let mut tiers: Vec<Vec<&[u8]>> = tiers
        .iter()
        .filter_map(Value::list)
        .map(|tier| tier.iter().filter_map(Value::bytes).collect())
        .collect();
    if tiers.iter().all(Vec::is_empty) {
        tiers = outer.bytes("announce").map(|url| vec![vec![url]]).unwrap_or_default();
    }
    let mut known: Vec<String> = Vec::new();
    let mut usable = Vec::new();
    for tier in tiers {
        let mut urls = Vec::new();
        for url in tier.into_iter().filter_map(|url| tracker_url(std::str::from_utf8(url).ok()?)) {
            if known.len() < MAX_TRACKERS && !known.contains(&url) {
                known.push(url.clone());
                urls.push(url);
            }
        }
        if !urls.is_empty() {
            usable.push(urls);
        }
    }
    usable
}

/// `None` for kinds that do not exist here, such as those for browsers.
fn tracker_url(text: &str) -> Option<String> {
    let url = Url::parse(text.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https" | "udp") && url.has_host()).then(|| url.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Magnet {
    pub info_hash: InfoHash,
    pub name: Option<String>,
    pub trackers: Vec<String>,
    pub peers: Vec<SocketAddr>,
    pub files: Option<Vec<u32>>,
}

impl Magnet {
    pub fn parse(link: &str) -> Result<Self, String> {
        let url = Url::parse(link.trim()).ok().filter(|url| url.scheme() == "magnet");
        let url = url.ok_or("this is not a valid magnet link")?;
        let mut magnet = Self {
            info_hash: InfoHash([0; 20]),
            name: None,
            trackers: Vec::new(),
            peers: Vec::new(),
            files: None,
        };
        let (mut hash, mut has_newer) = (None, false);
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "xt" => {
                    let topic = value.to_ascii_lowercase();
                    hash = hash.or(topic.strip_prefix("urn:btih:").and_then(info_hash));
                    has_newer |= topic.starts_with("urn:btmh:");
                }
                "dn" if !value.trim().is_empty() => magnet.name = Some(value.into_owned()),
                "so" => magnet.files = selection(&value),
                // A handshake holds bytes that the link has chosen, and other services may obey them.
                "x.pe" => {
                    let peer = value.parse::<SocketAddr>().ok();
                    magnet.peers.extend(peer.filter(|peer| is_credible(*peer, address::UNKNOWN)));
                }
                key if key == "tr" || key.starts_with("tr.") => {
                    if let Some(tracker) = tracker_url(&value)
                        && magnet.trackers.len() < MAX_TRACKERS
                        && !magnet.trackers.contains(&tracker)
                    {
                        magnet.trackers.push(tracker);
                    }
                }
                _ => {}
            }
        }
        magnet.info_hash = hash.ok_or(match has_newer {
            true => "this torrent only has version 2 of the format, which is not supported yet",
            false => "this magnet link does not belong to a torrent",
        })?;
        Ok(magnet)
    }

    pub fn facts(self) -> MagnetFacts {
        MagnetFacts {
            info_hash: self.info_hash.to_string(),
            name: self.name,
            trackers: self.trackers,
            files: self.files,
        }
    }
}

/// 40 hexadecimal digits or, from older programs, 32 characters of Base32.
fn info_hash(text: &str) -> Option<InfoHash> {
    let bits = match text.len() {
        40 => 4,
        32 => 5,
        _ => return None,
    };
    let (mut hash, mut buffer, mut filled) = (Vec::with_capacity(20), 0u32, 0);
    for character in text.chars() {
        let digit = match bits {
            4 => character.to_digit(16)?,
            _ => match character {
                'a'..='z' => character as u32 - 'a' as u32,
                '2'..='7' => character as u32 - '2' as u32 + 26,
                _ => return None,
            },
        };
        buffer = buffer << bits | digit;
        filled += bits;
        if filled >= 8 {
            filled -= 8;
            hash.push((buffer >> filled) as u8);
        }
    }
    hash.try_into().ok().map(InfoHash)
}

/// `0,2,4-6`
fn selection(text: &str) -> Option<Vec<u32>> {
    const MOST: usize = 100_000;
    let mut files = Vec::new();
    for part in text.split(',') {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last) = (first.trim().parse::<u32>().ok()?, last.trim().parse::<u32>().ok()?);
        if last.checked_sub(first)? as usize >= MOST - files.len().min(MOST) {
            return None;
        }
        files.extend(first..=last);
    }
    (!files.is_empty()).then_some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(entries: &str, pieces: usize) -> Vec<u8> {
        format!(
            "d{entries}4:name1:n12:piece lengthi16384e6:pieces{}:{}e",
            pieces * 20,
            "h".repeat(pieces * 20)
        )
        .into_bytes()
    }

    fn torrent(info: &[u8]) -> Vec<u8> {
        [b"d8:announce20:http://a.example/ann4:info", info, b"e"].concat()
    }

    #[test]
    fn a_single_file() {
        let info = info("6:lengthi40000e", 3);
        let parsed = Metainfo::parse(&torrent(&info)).unwrap();
        assert_eq!(parsed.info_hash.0, <Hash>::from(Sha1::digest(&info)));
        assert!(parsed.is_file && !parsed.is_private);
        assert_eq!((parsed.pieces(), parsed.total, parsed.piece_size(2)), (3, 40_000, 40_000 - 2 * 16_384));
        assert_eq!(parsed.trackers, [["http://a.example/ann"]]);
        assert_eq!(parsed.files[0].path, ["n"]);
        // What a peer sends for a magnet link leads to the same torrent.
        let wrapped = Metainfo::parse(&wrap(&info, &["udp://t.example:1".into()])).unwrap();
        assert_eq!(wrapped.info_hash, parsed.info_hash);
        assert_eq!(wrapped.trackers, [["udp://t.example:1"]]);
    }

    #[test]
    fn several_files() {
        let files = "5:filesld6:lengthi10000e4:pathl1:a5:b.txteed4:attr1:p6:lengthi6384e4:pathl4:.pad1:0eed\
                     6:lengthi0e4:pathl5:emptyeed6:lengthi5e4:pathl1:ce10:path.utf-8leee";
        assert!(Metainfo::parse(&torrent(&info(files, 2))).is_err(), "an empty path");
        let files = files.replace("10:path.utf-8le", "10:path.utf-8l2:äe");
        let parsed = Metainfo::parse(&torrent(&info(&files, 2))).unwrap();
        assert_eq!(
            parsed.files.iter().map(|file| file.start).collect::<Vec<_>>(),
            [0, 10_000, 16_384, 16_384]
        );
        assert_eq!(parsed.files[3].path, ["ä"]);
        assert_eq!(parsed.pieces_of(&parsed.files[3]), 1..2);
        assert_eq!(parsed.files_in(9_999, 16_385).map(|(index, _)| index).collect::<Vec<_>>(), [0, 1, 3]);
        let listed = parsed.facts().files;
        assert_eq!(listed.iter().map(|file| file.index).collect::<Vec<_>>(), [0, 2, 3]);
        assert_eq!(listed[0].path, "a/b.txt");
    }

    #[test]
    fn damaged_torrents_are_refused() {
        for bad in [
            info("6:lengthi40000e", 2),
            info("6:lengthi-5e", 1),
            info("6:lengthi0e", 0),
            info("", 1),
            info("5:filesle", 0),
            info("5:filesld6:lengthi9223372036854775807e4:pathl1:aeed6:lengthi9e4:pathl1:beee", 1),
            b"de".to_vec(),
        ] {
            assert!(Metainfo::parse(&torrent(&bad)).is_err(), "{}", String::from_utf8_lossy(&bad));
        }
        let newer = b"d12:meta versioni2e4:name1:n12:piece lengthi16384ee";
        assert!(Metainfo::parse(&torrent(newer)).unwrap_err().contains("version 2"));
        assert!(Metainfo::parse(b"<html>").is_err());
    }

    #[test]
    fn trackers_come_in_tiers() {
        let outer = b"d13:announce-listll13:http://a.exa/9:wss://b.cel11:udp://c.d:11:xel13:http://a.exa/ee8:announce1:ze";
        let outer = bencode::parse(outer).unwrap();
        assert_eq!(trackers(&outer), [["http://a.exa/"], ["udp://c.d:1"]]);
    }

    #[test]
    fn magnet_links() {
        let hash = "c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
        let magnet = Magnet::parse(&format!(
            "magnet:?xt=urn:btih:{}&dn=A%20b+c&tr=udp%3A%2F%2Ft.example%3A80&tr.1=http://u.example/a&tr=wss://x.y\
             &x.pe=8.8.8.8:7&x.pe=[2001:4860:4860::8888]:8&x.pe=127.0.0.1:6379&x.pe=192.168.1.1:80&so=0,2,4-6",
            hash.to_uppercase()
        ))
        .unwrap();
        assert_eq!(magnet.info_hash.to_string(), hash);
        assert_eq!(magnet.name.as_deref(), Some("A b c"));
        assert_eq!(magnet.trackers, ["udp://t.example:80", "http://u.example/a"]);
        assert_eq!(magnet.peers.len(), 2);
        assert_eq!(magnet.files, Some(vec![0, 2, 4, 5, 6]));
        let base32 = Magnet::parse("magnet:?xt=urn:btih:YEX6DQDLXISUVHOJ6UM3GNNKPQJWPKEK").unwrap();
        assert_eq!(base32.info_hash.to_string(), hash);
        for bad in [
            "http://example.com/",
            "magnet:?dn=x",
            "magnet:?xt=urn:btih:12",
            "magnet:?xt=urn:btih:ä12fe1c06bba254a9dc9f519b335aa7c1367a88",
            "magnet:?xt=urn:sha1:YEX6DQDLXISUVHOJ6UM3GNNKPQJWPKEK",
        ] {
            assert!(Magnet::parse(bad).is_err(), "{bad}");
        }
        let newer =
            Magnet::parse("magnet:?xt=urn:btmh:1220caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28");
        assert!(newer.unwrap_err().contains("version 2"));
        assert_eq!(selection("0-4294967295"), None);
        assert_eq!(selection("5-3"), None);
    }
}
