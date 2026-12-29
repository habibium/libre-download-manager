//! Torrent files and the choice of what to fetch from them.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use ldm_ipc::protocol::{InspectParams, MAX_MESSAGE_BYTES};
use ldm_ipc::types::TorrentFile;

/// A request holds the file in Base64, next to a little else.
const MAX_TORRENT_BYTES: u64 = (MAX_MESSAGE_BYTES as u64 - 64 * 1024) / 4 * 3;
/// More than any torrent has, few enough to list them all.
const MAX_FILES: u32 = 1_000_000;

/// Where a download comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Link(String),
    /// Content in Base64.
    Torrent(String),
}

impl From<Source> for InspectParams {
    fn from(source: Source) -> Self {
        match source {
            Source::Link(url) => Self { url: Some(url), torrent: None },
            Source::Torrent(content) => Self { url: None, torrent: Some(content) },
        }
    }
}

pub fn is_magnet(text: &str) -> bool {
    text.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("magnet:"))
}

/// A link that leads to a torrent, as far as one can tell.
pub fn is_torrent_link(text: &str) -> bool {
    let path = text.split(['?', '#']).next().unwrap_or_default();
    is_magnet(text) || (text.contains("://") && has_torrent_name(path))
}

fn has_torrent_name(path: &str) -> bool {
    path.len() > 8
        && path.is_char_boundary(path.len() - 8)
        && path[path.len() - 8..].eq_ignore_ascii_case(".torrent")
}

/// Takes a link or the name of a local torrent file. Leaves odd links to the engine, which
/// explains what is wrong.
pub fn source(text: &str) -> Result<Source, String> {
    let path = match text.strip_prefix("file://") {
        Some(path) => PathBuf::from(decode_percent(path)),
        None if is_magnet(text) || text.contains("://") => return Ok(Source::Link(text.into())),
        None => PathBuf::from(text),
    };
    if !has_torrent_name(text) && !path.is_file() {
        return Ok(Source::Link(text.into()));
    }
    read(&path).map(Source::Torrent)
}

fn read(path: &Path) -> Result<String, String> {
    let name = path.display();
    let size = fs::metadata(path).map_err(|error| describe(path, &error))?.len();
    let too_large = format!("{name} is too large for a torrent file");
    if size > MAX_TORRENT_BYTES {
        return Err(too_large);
    }
    let content = fs::read(path).map_err(|error| describe(path, &error))?;
    match content.as_slice() {
        content if content.len() as u64 > MAX_TORRENT_BYTES => Err(too_large),
        // A dictionary whose first key has a length.
        [b'd', b'0'..=b'9', ..] => Ok(base64(&content)),
        _ => Err(format!("{name} is not a torrent file")),
    }
}

fn describe(path: &Path, error: &io::Error) -> String {
    match error.kind() {
        ErrorKind::NotFound => format!("there is no file {}", path.display()),
        ErrorKind::PermissionDenied => format!("{} may not be read", path.display()),
        _ => format!("{}: {error}", path.display()),
    }
}

fn decode_percent(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let hex = tail.get(..2).and_then(|hex| str::from_utf8(hex).ok());
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()).filter(|_| *first == b'%') {
            Some(byte) => {
                bytes.push(byte);
                rest = &tail[2..];
            }
            None => {
                bytes.push(*first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let bits =
            chunk.iter().enumerate().fold(0, |bits, (i, &byte)| bits | u32::from(byte) << (16 - 8 * i));
        for index in 0..4 {
            let digit = DIGITS[(bits >> (18 - 6 * index) & 63) as usize];
            text.push(if index <= chunk.len() { digit.into() } else { '=' });
        }
    }
    text
}

/// "1,3-5" or "all". Files are counted from one, the engine counts from zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    All,
    Numbers(BTreeSet<u32>),
}

impl Selection {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.trim().eq_ignore_ascii_case("all") {
            return Ok(Self::All);
        }
        let mut numbers = BTreeSet::new();
        for part in text.split(',').map(str::trim).filter(|part| !part.is_empty()) {
            let (first, last) = part.split_once('-').unwrap_or((part, part));
            let number =
                |text: &str| text.trim().parse().ok().filter(|number| (1..=MAX_FILES).contains(number));
            match (number(first), number(last)) {
                (Some(first), Some(last)) if first <= last => numbers.extend(first..=last),
                _ => return Err(format!("'{part}' is not a file number. Examples: 1,3-5 or all")),
            }
        }
        if numbers.is_empty() {
            return Err("no files given. Examples: 1,3-5 or all".into());
        }
        Ok(Self::Numbers(numbers))
    }

    /// `None` stands for all of them.
    pub fn indexes(&self) -> Option<Vec<u32>> {
        match self {
            Self::All => None,
            Self::Numbers(numbers) => Some(numbers.iter().map(|number| number - 1).collect()),
        }
    }

    /// Counted from one.
    pub fn has(&self, number: usize) -> bool {
        match self {
            Self::All => true,
            Self::Numbers(numbers) => u32::try_from(number).is_ok_and(|number| numbers.contains(&number)),
        }
    }

    /// Fails for numbers that no file has.
    pub fn indexes_in(&self, files: &[TorrentFile]) -> Result<Vec<u32>, String> {
        let known: BTreeSet<u32> = files.iter().map(|file| file.index).collect();
        let Some(indexes) = self.indexes() else { return Ok(known.into_iter().collect()) };
        match indexes.iter().find(|index| !known.contains(index)) {
            Some(index) => Err(format!("there is no file {}, only {}", index + 1, files.len())),
            None => Ok(indexes),
        }
    }
}

/// Accepts a bare hash and finds out its kind by the length.
pub fn checksum(text: &str) -> Result<String, String> {
    let text = text.trim();
    let (kind, hash) = text.split_once(':').unwrap_or(("", text));
    let kind = kind.to_ascii_lowercase().replace('-', "");
    let expected = match hash.len() {
        32 => "md5",
        40 => "sha1",
        64 => "sha256",
        128 => "sha512",
        _ => "",
    };
    let is_hash = !expected.is_empty() && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
    if !is_hash || (!kind.is_empty() && kind != expected) {
        return Err(format!("'{text}' is not a checksum. Use sha256: and 64 hexadecimal digits"));
    }
    Ok(format!("{expected}:{}", hash.to_ascii_lowercase()))
}

/// A line of the tree of files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub depth: usize,
    pub name: String,
    /// Positions in the list of files; several for a folder.
    pub files: Vec<usize>,
    pub is_folder: bool,
}

pub fn tree(files: &[TorrentFile]) -> Vec<Row> {
    let mut order: Vec<(Vec<&str>, usize)> =
        files.iter().enumerate().map(|(index, file)| (file.path.split('/').collect(), index)).collect();
    order.sort();
    let mut rows: Vec<Row> = Vec::new();
    let mut open: Vec<(&str, usize)> = Vec::new();
    for (path, index) in order {
        let (name, folders) = path.split_last().expect("splitting yields at least one part");
        let shared = open.iter().zip(folders).take_while(|((open, _), folder)| open == *folder).count();
        open.truncate(shared);
        for folder in &folders[shared..] {
            open.push((folder, rows.len()));
            let depth = open.len() - 1;
            rows.push(Row { depth, name: (*folder).into(), files: Vec::new(), is_folder: true });
        }
        for (_, row) in &open {
            rows[*row].files.push(index);
        }
        rows.push(Row { depth: open.len(), name: (*name).into(), files: vec![index], is_folder: false });
    }
    rows
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn file(index: u32, path: &str, size: u64) -> TorrentFile {
        TorrentFile { index, path: path.into(), size, downloaded: size / 2, selected: true }
    }

    #[test]
    fn base64_of_every_length() {
        let pairs = [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")];
        for (plain, encoded) in pairs {
            assert_eq!(base64(plain.as_bytes()), encoded);
        }
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
    }

    #[test]
    fn links_are_left_to_the_engine() {
        for link in ["https://e.com/a.torrent", "MAGNET:?xt=urn:btih:abc", "ftp://e.com", "e.com/a.iso", ""] {
            assert_eq!(source(link), Ok(Source::Link(link.into())));
        }
        assert!(is_torrent_link("https://e.com/a.TORRENT?x=1") && is_torrent_link("magnet:?xt=1"));
        assert!(!is_torrent_link("https://e.com/a.iso") && !is_torrent_link("a.torrent"));
    }

    #[test]
    fn local_files_are_read_and_checked() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
        fs::write(path("a b.torrent"), "d4:infod4:name1:aee").unwrap();
        fs::write(path("page.torrent"), "<html>").unwrap();
        assert_eq!(source(&path("a b.torrent")), Ok(Source::Torrent(base64(b"d4:infod4:name1:aee"))));
        if cfg!(unix) {
            let uri = format!("file://{}", path("a%20b.torrent"));
            assert!(matches!(source(&uri), Ok(Source::Torrent(_))));
        }
        assert!(source(&path("page.torrent")).unwrap_err().contains("is not a torrent file"));
        assert!(source(&path("missing.torrent")).unwrap_err().contains("missing.torrent"));
    }

    #[test]
    fn selections() {
        let numbers = |text| Selection::parse(text).map(|selection| selection.indexes());
        assert_eq!(numbers("1,3-5"), Ok(Some(vec![0, 2, 3, 4])));
        assert_eq!(numbers(" 5 , 5,1 - 2"), Ok(Some(vec![0, 1, 4])));
        assert_eq!(numbers("All"), Ok(None));
        for wrong in ["", "0", "3-1", "a", "1-", "-1", "1-4000000000", ","] {
            assert!(Selection::parse(wrong).is_err(), "{wrong}");
        }
        let files = [file(0, "a", 1), file(1, "b", 1)];
        assert_eq!(Selection::parse("all").unwrap().indexes_in(&files), Ok(vec![0, 1]));
        assert_eq!(
            Selection::parse("2-3").unwrap().indexes_in(&files),
            Err("there is no file 3, only 2".into())
        );
    }

    #[test]
    fn checksums() {
        let hash = "AB".repeat(32);
        let expected = format!("sha256:{}", "ab".repeat(32));
        assert_eq!(checksum(&hash), Ok(expected.clone()));
        assert_eq!(checksum(&format!("SHA-256:{hash}")), Ok(expected));
        assert_eq!(checksum(&"0".repeat(32)), Ok(format!("md5:{}", "0".repeat(32))));
        for wrong in ["", "sha256:abc", "sha1:".to_owned().as_str(), &format!("md5:{hash}"), &"xy".repeat(32)]
        {
            assert!(checksum(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn files_become_a_tree() {
        let files =
            [file(0, "b/2.txt", 1), file(1, "readme", 1), file(2, "b/c/3.txt", 1), file(3, "a/1.txt", 1)];
        let rows: Vec<(usize, String, Vec<usize>)> =
            tree(&files).into_iter().map(|row| (row.depth, row.name, row.files)).collect();
        let row = |depth, name: &str, files: &[usize]| (depth, name.to_owned(), files.to_vec());
        assert_eq!(
            rows,
            [
                row(0, "a", &[3]),
                row(1, "1.txt", &[3]),
                row(0, "b", &[0, 2]),
                row(1, "2.txt", &[0]),
                row(1, "c", &[2]),
                row(2, "3.txt", &[2]),
                row(0, "readme", &[1]),
            ]
        );
    }
}
