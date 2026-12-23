//! Reproducible file contents of any size without storing them.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

const BLOCK: usize = 64 * 1024;
const TABLE: usize = 1024 * 1024;

/// Every 64 KiB block is a window into one random table, at a position chosen
/// by seed and block number. Serving is therefore a plain copy, which keeps
/// even debug builds fast, and misplaced bytes still never match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Content {
    pub seed: u64,
    pub size: u64,
}

impl Content {
    pub const fn new(seed: u64, size: u64) -> Self {
        Self { seed, size }
    }

    /// The bytes from `offset` to the end of their block; empty at the end of the file.
    pub fn slice(&self, offset: u64) -> &'static [u8] {
        if offset >= self.size {
            return &[];
        }
        let within = (offset % BLOCK as u64) as usize;
        let window = (mix(mix(self.seed) ^ (offset / BLOCK as u64)) % TABLE as u64) as usize;
        let length = ((BLOCK - within) as u64).min(self.size - offset) as usize;
        &table()[window + within..][..length]
    }

    /// Bytes `start..end`; for small pieces only.
    pub fn bytes(&self, start: u64, end: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity((end - start) as usize);
        let mut position = start;
        while position < end {
            let slice = self.slice(position);
            assert!(!slice.is_empty(), "range {start}..{end} exceeds {} bytes", self.size);
            let take = slice.len().min((end - position) as usize);
            out.extend_from_slice(&slice[..take]);
            position += take as u64;
        }
        out
    }

    pub fn sha256(&self) -> String {
        let mut hasher = Sha256::new();
        let mut position = 0;
        while position < self.size {
            let slice = self.slice(position);
            hasher.update(slice);
            position += slice.len() as u64;
        }
        hex(&hasher.finalize())
    }

    /// As in HTTP headers.
    pub fn sha256_base64(&self) -> String {
        const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let hash = self.sha256();
        let bytes: Vec<u32> =
            (0..32).map(|i| u32::from_str_radix(&hash[2 * i..][..2], 16).unwrap()).collect();
        let mut text = String::new();
        for group in bytes.chunks(3) {
            let bits = group.iter().fold(0, |bits, byte| bits << 8 | byte) << (8 * (3 - group.len()));
            text.extend(
                (0..=group.len()).map(|i| char::from(ALPHABET[(bits >> (18 - 6 * i) & 63) as usize])),
            );
        }
        text + "="
    }

    /// `Ok(None)` when the file is identical, otherwise what is wrong with it.
    pub fn compare_file(&self, path: &Path) -> io::Result<Option<String>> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        if length != self.size {
            return Ok(Some(format!("the file has {length} bytes instead of {}", self.size)));
        }
        let mut buffer = vec![0; BLOCK];
        let mut position = 0;
        while position < self.size {
            let expected = self.slice(position);
            let actual = &mut buffer[..expected.len()];
            file.read_exact(actual)?;
            if actual != expected {
                let at = actual.iter().zip(expected).position(|(a, b)| a != b).unwrap_or(0);
                let zeros =
                    if actual[at..].iter().all(|byte| *byte == 0) { ", only zeros there" } else { "" };
                return Ok(Some(format!(
                    "first difference at byte {} of {length}{zeros}",
                    position + at as u64
                )));
            }
            position += expected.len() as u64;
        }
        Ok(None)
    }

    #[track_caller]
    pub fn assert_file(&self, path: &Path) {
        match self.compare_file(path) {
            Ok(None) => {}
            Ok(Some(difference)) => panic!("{}: {difference}", path.display()),
            Err(error) => panic!("{}: {error}", path.display()),
        }
    }
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; BLOCK];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(&hasher.finalize())),
            read => hasher.update(&buffer[..read]),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn table() -> &'static [u8] {
    static CELL: OnceLock<Vec<u8>> = OnceLock::new();
    CELL.get_or_init(|| {
        (0..((TABLE + BLOCK) / 8) as u64).flat_map(|index| mix(index).to_le_bytes()).collect()
    })
}

/// SplitMix64.
pub(crate) fn mix(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_offset_agrees_with_the_whole() {
        let content = Content::new(7, 300_001);
        let whole = content.bytes(0, content.size);
        for (start, end) in [(0, 1), (65_535, 65_537), (100_000, 299_999), (300_000, 300_001)] {
            assert_eq!(content.bytes(start, end), whole[start as usize..end as usize]);
        }
        assert!(content.slice(content.size).is_empty());
    }

    #[test]
    fn seeds_and_blocks_differ() {
        let (a, b) = (Content::new(1, 1 << 40), Content::new(2, 1 << 40));
        assert_ne!(a.bytes(0, 64), b.bytes(0, 64));
        assert_ne!(a.bytes(0, 64), a.bytes(65_536, 65_600));
        assert_ne!(a.bytes(1 << 39, (1 << 39) + 64), a.bytes(0, 64));
    }

    #[test]
    fn known_hash() {
        assert_eq!(
            Content::new(1, 0).sha256(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(Content::new(1, 0).sha256_base64(), "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=");
    }

    #[test]
    fn compares_and_hashes_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        let content = Content::new(3, 200_000);
        let mut bytes = content.bytes(0, content.size);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(content.compare_file(&path).unwrap(), None);
        assert_eq!(sha256_file(&path).unwrap(), content.sha256());

        bytes[150_000] ^= 1;
        std::fs::write(&path, &bytes).unwrap();
        assert!(content.compare_file(&path).unwrap().unwrap().contains("150000"));
        std::fs::write(&path, &bytes[..100]).unwrap();
        assert!(content.compare_file(&path).unwrap().is_some());
    }
}
