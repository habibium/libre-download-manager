//! What a finished file is compared with.

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use md5::Digest;
use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY, SHA256, SHA512};
use serde::{Deserialize, Serialize};

const READ_BUFFER: usize = 256 * 1024;

/// From weak to strong.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Algorithm {
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

impl Algorithm {
    /// `SHA` alone is SHA-1 in RFC 3230.
    pub fn parse(name: &str) -> Option<Self> {
        let name: String = name.chars().filter(|c| !matches!(c, '-' | '_')).collect();
        match name.to_ascii_lowercase().as_str() {
            "md5" => Some(Self::Md5),
            "sha" | "sha1" => Some(Self::Sha1),
            "sha256" => Some(Self::Sha256),
            "sha512" => Some(Self::Sha512),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Md5 => "MD5",
            Self::Sha1 => "SHA-1",
            Self::Sha256 => "SHA-256",
            Self::Sha512 => "SHA-512",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Md5 => "md5",
            Self::Sha1 => "sha1",
            Self::Sha256 => "sha256",
            Self::Sha512 => "sha512",
        }
    }

    fn length(self) -> usize {
        match self {
            Self::Md5 => 16,
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha512 => 64,
        }
    }

    /// Nobody can make another file with the same hash. The weak ones only reveal accidents.
    pub fn is_strong(self) -> bool {
        self >= Self::Sha256
    }
}

/// Written as `sha256:` and the hash in hexadecimal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct Checksum {
    pub algorithm: Algorithm,
    value: Vec<u8>,
}

impl Checksum {
    /// Takes the hash in hexadecimal or Base64.
    pub fn new(algorithm: Algorithm, text: &str) -> Option<Self> {
        let value = if text.len() == 2 * algorithm.length() { from_hex(text) } else { from_base64(text) };
        value.filter(|value| value.len() == algorithm.length()).map(|value| Self { algorithm, value })
    }

    /// The error is fit for the user.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (name, hash) = text.trim().split_once(':').unwrap_or_default();
        let algorithm = Algorithm::parse(name.trim())
            .ok_or("a checksum has to begin with sha256:, sha512:, sha1: or md5:")?;
        Self::new(algorithm, hash.trim()).ok_or_else(|| {
            let digits = 2 * algorithm.length();
            format!("this is not a {} checksum, which has {digits} hexadecimal digits", algorithm.label())
        })
    }
}

impl fmt::Display for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:", self.algorithm.prefix())?;
        self.value.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl TryFrom<String> for Checksum {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        Self::parse(&text)
    }
}

impl From<Checksum> for String {
    fn from(checksum: Checksum) -> Self {
        checksum.to_string()
    }
}

/// The strongest hash of the whole file in the headers of an answer.
///
/// In a redirect, `Repr-Digest` describes the text of the redirect (RFC 9530), but `Digest` the
/// file (RFC 6249).
pub(crate) fn announced(headers: &[(String, String)], is_redirect: bool) -> Option<Checksum> {
    let all = |wanted: &'static str| {
        let lines = headers.iter().filter(move |(name, _)| name == wanted);
        lines.flat_map(|(_, value)| value.split(',')).filter_map(|entry| entry.split_once('='))
    };
    let checksum = |(name, value): (&str, &str)| Checksum::new(Algorithm::parse(name.trim())?, value.trim());
    let plain = all("digest").filter_map(checksum);
    let structured = all("repr-digest").filter(|_| !is_redirect).filter_map(|(name, value)| {
        let value = value.split(';').next()?.trim();
        checksum((name, value.strip_prefix(':')?.strip_suffix(':')?))
    });
    plain.chain(structured).max_by_key(|checksum| checksum.algorithm)
}

enum Hasher {
    Md5(md5::Md5),
    Ring(Context),
}

impl Hasher {
    fn new(algorithm: Algorithm) -> Self {
        match algorithm {
            Algorithm::Md5 => Self::Md5(md5::Md5::new()),
            Algorithm::Sha1 => Self::Ring(Context::new(&SHA1_FOR_LEGACY_USE_ONLY)),
            Algorithm::Sha256 => Self::Ring(Context::new(&SHA256)),
            Algorithm::Sha512 => Self::Ring(Context::new(&SHA512)),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Md5(hasher) => hasher.update(bytes),
            Self::Ring(context) => context.update(bytes),
        }
    }

    fn finish(self) -> Vec<u8> {
        match self {
            Self::Md5(hasher) => hasher.finalize().to_vec(),
            Self::Ring(context) => context.finish().as_ref().to_vec(),
        }
    }
}

/// Compares a file with all of `expected` and returns the first that does not match. `read` learns
/// how far it is and stops the work by returning false, which results in `Interrupted`.
pub(crate) fn mismatch(
    path: &Path,
    expected: &[Checksum],
    mut read: impl FnMut(u64) -> bool,
) -> io::Result<Option<Checksum>> {
    let mut file = File::open(path)?;
    let mut hashers: Vec<Hasher> = expected.iter().map(|checksum| Hasher::new(checksum.algorithm)).collect();
    let mut buffer = vec![0; READ_BUFFER];
    let mut position = 0;
    loop {
        if !read(position) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let length = match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(length) => length,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hashers.iter_mut().for_each(|hasher| hasher.update(&buffer[..length]));
        position += length as u64;
    }
    let mut pairs = hashers.into_iter().zip(expected);
    Ok(pairs.find_map(|(hasher, expected)| (hasher.finish() != expected.value).then(|| expected.clone())))
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits: Option<Vec<u8>> = text.chars().map(|c| Some(c.to_digit(16)? as u8)).collect();
    Some(digits?.chunks(2).map(|pair| pair[0] << 4 | pair[1]).collect())
}

/// With or without the padding at the end.
fn from_base64(text: &str) -> Option<Vec<u8>> {
    let digits = text.trim_end_matches('=');
    if text.len() - digits.len() > 2 || digits.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(digits.len() * 3 / 4);
    let (mut bits, mut count) = (0u32, 0);
    for c in digits.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    (bits == 0).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &[u8] = b"The quick brown fox jumps over the lazy dog";
    const SHA256: &str = "sha256:d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592";
    const ALL: [&str; 4] = [
        "md5:9e107d9d372bb6826bd81d3542a419d6",
        "sha1:2fd4e1c67a2d28fced849ee1bb76e7391b93eb12",
        SHA256,
        "sha512:07e547d9586f6a73f73fbac0435ed76951218fb7d0c8d788a309d785436bbb64\
         2e93a252a954f23912547d1e8a3b5ed6e1bfd7097821233fa0538f3db854fee6",
    ];

    #[test]
    fn hexadecimal_and_base64_are_the_same() {
        for (hex, base64) in [
            (ALL[0], "MD5:nhB9nTcrtoJr2B01QqQZ1g=="),
            (ALL[1], "sha-1:L9ThxnotKPzthJ7hu3bnORuT6xI"),
            (ALL[2], "SHA-256:16j7swfXgJRpypq8sAguT41WUeRtPNt2LQLQvzfJ5ZI="),
        ] {
            let checksum = Checksum::parse(base64).unwrap();
            assert_eq!(checksum.to_string(), hex);
            assert_eq!(Checksum::parse(&hex.to_uppercase()), Ok(checksum));
        }
    }

    #[test]
    fn nonsense_is_rejected() {
        let hash = &SHA256[7..];
        for text in [
            "",
            hash,
            "sha256:",
            "crc32:00000000",
            &format!("sha512:{hash}"),
            &format!("sha256:{}", &hash[1..]),
            &format!("sha256:{}g", &hash[1..]),
            &format!("sha256:é{}", &hash[2..]),
            "sha256:16j7swfXgJRpypq8sAguT41WUeRtPNt2LQLQvzfJ5Z*=",
            "md5:nhB9nTcrtoJr2B01QqQZ1h==",
            "md5:====",
        ] {
            assert!(!Checksum::parse(text).unwrap_err().is_empty(), "{text}");
        }
    }

    #[test]
    fn files_are_compared_with_every_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, TEXT).unwrap();
        let mut expected = ALL.map(|text| Checksum::parse(text).unwrap());
        assert_eq!(mismatch(&path, &expected, |_| true).unwrap(), None);
        for index in 0..expected.len() {
            expected[index].value[3] ^= 1;
            assert_eq!(mismatch(&path, &expected, |_| true).unwrap(), Some(expected[index].clone()));
            expected[index].value[3] ^= 1;
        }
        let stopped = mismatch(&path, &expected, |position| position == 0).unwrap_err();
        assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn headers() {
        let read = |lines: &[(&str, &str)], is_redirect| {
            let headers: Vec<_> =
                lines.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
            announced(&headers, is_redirect).map(|checksum| checksum.to_string())
        };
        // As MirrorBrain sends them, next to a redirect.
        let separate = [
            ("digest", "MD5=nhB9nTcrtoJr2B01QqQZ1g=="),
            ("digest", "SHA=L9ThxnotKPzthJ7hu3bnORuT6xI="),
            ("digest", "SHA-256=16j7swfXgJRpypq8sAguT41WUeRtPNt2LQLQvzfJ5ZI="),
        ];
        assert_eq!(read(&separate, true).as_deref(), Some(SHA256));
        assert_eq!(read(&separate[..2], false).as_deref(), Some(ALL[1]));
        let joined =
            [("digest", "id-sha-256=x, unixsum=30637,sha-256=16j7swfXgJRpypq8sAguT41WUeRtPNt2LQLQvzfJ5ZI=")];
        assert_eq!(read(&joined, false).as_deref(), Some(SHA256));
        let structured = [(
            "repr-digest",
            "md5=:nhB9nTcrtoJr2B01QqQZ1g==:, sha-256=:16j7swfXgJRpypq8sAguT41WUeRtPNt2LQLQvzfJ5ZI=:;x=1",
        )];
        assert_eq!(read(&structured, false).as_deref(), Some(SHA256));
        assert_eq!(read(&structured, true), None);
        assert_eq!(read(&[("repr-digest", "sha-256=16j7"), ("digest", "sha-256")], false), None);
        assert_eq!(read(&[("content-digest", structured[0].1)], false), None);
    }
}
