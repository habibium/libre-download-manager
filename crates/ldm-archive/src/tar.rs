//! Tar archives of all common programs: old ones, `ustar`, GNU and POSIX (`pax`).

use std::io::{BufRead, Read};

use crate::folder::{Folder, Traits};
use crate::{Error, decoding, read_up_to};

pub const BLOCK: usize = 512;
/// Of a long name or a list of properties.
const MAX_EXTRA: u64 = 1024 * 1024;

type Block = [u8; BLOCK];

/// Whether an archive begins here. An empty one is no use to anybody.
pub fn is_header(start: &[u8]) -> bool {
    start.first_chunk().is_some_and(|block| has_checksum(block) && block[0] != 0)
}

/// Of all bytes, with spaces in its own place. Some old programs took them for signed numbers.
fn has_checksum(block: &Block) -> bool {
    let bytes =
        || block.iter().enumerate().map(|(at, byte)| if (148..156).contains(&at) { b' ' } else { *byte });
    let Some(expected) = number(&block[148..156]) else { return false };
    expected == bytes().map(u64::from).sum()
        || i64::try_from(expected).is_ok_and(|sum| sum == bytes().map(|byte| i64::from(byte as i8)).sum())
}

/// In octal digits, or in binary for what does not fit.
fn number(field: &[u8]) -> Option<u64> {
    if let [first, rest @ ..] = field
        && *first >= 0x80
    {
        // Negative ones only make sense as times.
        if *first != 0x80 {
            return None;
        }
        return rest
            .iter()
            .try_fold(0u64, |value, byte| (value >> 56 == 0).then_some(value << 8 | u64::from(*byte)));
    }
    let digits =
        field.iter().skip_while(|byte| **byte == b' ').take_while(|byte| !matches!(**byte, b' ' | 0));
    digits.into_iter().try_fold(0u64, |value, digit| {
        (matches!(digit, b'0'..=b'7') && value >> 61 == 0).then(|| value << 3 | u64::from(digit - b'0'))
    })
}

/// Up to the first zero.
fn text(field: &[u8]) -> String {
    let length = field.iter().position(|byte| *byte == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..length]).into_owned()
}

/// What the entries before another one say about it.
#[derive(Default)]
struct Extra {
    name: Option<String>,
    target: Option<String>,
    size: Option<u64>,
    modified: Option<i64>,
    is_sparse: bool,
}

pub fn unpack(source: &mut impl BufRead, folder: &mut Folder<'_>) -> Result<(), Error> {
    let mut extra = Extra::default();
    loop {
        let mut block: Block = [0; BLOCK];
        let length = read_up_to(source, &mut block).map_err(decoding)?;
        // The proper end is two empty blocks, but not every program writes them.
        if length == 0 || block == [0; BLOCK] {
            return finish(source, folder);
        }
        if length < BLOCK || !has_checksum(&block) {
            return Err(Error::Damaged);
        }
        let kind = block[156];
        let own_size = number(&block[124..136]).ok_or(Error::Damaged)?;
        if matches!(kind, b'L' | b'K' | b'x' | b'g') {
            folder.count_entry()?;
            let content = read_extra(source, own_size, folder)?;
            match kind {
                b'L' => extra.name = Some(text(&content)),
                b'K' => extra.target = Some(text(&content)),
                b'x' => read_properties(&content, &mut extra)?,
                // They hold for all that follow, and none of them matters here.
                _ => {}
            }
            continue;
        }
        let Extra { name, target, size, modified, is_sparse } = std::mem::take(&mut extra);
        let size = size.unwrap_or(own_size);
        let name = name.unwrap_or_else(|| own_name(&block));
        let target = target.unwrap_or_else(|| text(&block[157..257]));
        let traits = Traits {
            is_executable: number(&block[100..108]).is_some_and(|mode| mode & 0o111 != 0),
            modified: modified.or_else(|| i64::try_from(number(&block[136..148])?).ok()),
        };
        // Links have no content, whatever their size says.
        let mut stored = size;
        match kind {
            _ if is_sparse || kind == b'S' => return Err(Error::Unsupported("files with holes")),
            b'M' => return Err(Error::Unsupported("several parts")),
            b'0' | b'7' | 0 if !name.ends_with('/') => {
                let mut content = source.take(size);
                folder.add_file(&name, traits, Some(size), &mut content)?;
                skip(source, size.next_multiple_of(BLOCK as u64) - size)?;
                continue;
            }
            b'0' | b'7' | 0 | b'5' | b'D' => folder.add_folder(&name)?,
            b'1' => {
                folder.add_hard_link(&name, &target)?;
                stored = 0;
            }
            b'2' => {
                folder.add_link(&name, &target)?;
                stored = 0;
            }
            _ => {
                folder.count_entry()?;
                folder.leave_out();
            }
        }
        folder.count(stored)?;
        skip(source, stored.checked_next_multiple_of(BLOCK as u64).ok_or(Error::Damaged)?)?;
    }
}

/// Reads on, because compressed files have their checksums at the very end. Usually, only zeros follow. Another
/// archive in there does not count, as for `tar` itself, but it must not get lost either.
fn finish(source: &mut impl BufRead, folder: &mut Folder<'_>) -> Result<(), Error> {
    let mut is_empty = true;
    loop {
        let rest = source.fill_buf().map_err(decoding)?;
        let length = rest.len();
        is_empty &= rest.iter().all(|byte| *byte == 0);
        source.consume(length);
        if length == 0 {
            break;
        }
        folder.count(length as u64)?;
    }
    if !is_empty {
        folder.leave_out();
    }
    Ok(())
}

fn own_name(block: &Block) -> String {
    let name = text(&block[..100]);
    let prefix = if &block[257..263] == b"ustar\0" { text(&block[345..500]) } else { String::new() };
    if prefix.is_empty() { name } else { format!("{prefix}/{name}") }
}

fn read_extra(source: &mut impl BufRead, size: u64, folder: &mut Folder<'_>) -> Result<Vec<u8>, Error> {
    if size > MAX_EXTRA {
        return Err(Error::Damaged);
    }
    folder.count(size)?;
    let mut content = Vec::new();
    source.take(size).read_to_end(&mut content).map_err(decoding)?;
    if content.len() as u64 != size {
        return Err(Error::Damaged);
    }
    skip(source, size.next_multiple_of(BLOCK as u64) - size)?;
    Ok(content)
}

/// Lines such as "30 mtime=1350244992.023960108\n", which begin with their own length.
fn read_properties(mut content: &[u8], extra: &mut Extra) -> Result<(), Error> {
    while !content.is_empty() {
        let space = content.iter().position(|byte| *byte == b' ').ok_or(Error::Damaged)?;
        let length =
            std::str::from_utf8(&content[..space]).ok().and_then(|length| length.parse::<usize>().ok());
        let length =
            length.filter(|length| (space + 1..=content.len()).contains(length)).ok_or(Error::Damaged)?;
        let line = &content[space + 1..length];
        content = &content[length..];
        let line = String::from_utf8_lossy(line.strip_suffix(b"\n").unwrap_or(line));
        let (key, value) = line.split_once('=').ok_or(Error::Damaged)?;
        match key {
            "path" => extra.name = Some(value.to_owned()),
            "linkpath" => extra.target = Some(value.to_owned()),
            "size" => extra.size = Some(value.parse().map_err(|_| Error::Damaged)?),
            "mtime" => extra.modified = value.split('.').next().and_then(|seconds| seconds.parse().ok()),
            _ => extra.is_sparse |= key.starts_with("GNU.sparse."),
        }
    }
    Ok(())
}

fn skip(source: &mut impl BufRead, mut bytes: u64) -> Result<(), Error> {
    while bytes > 0 {
        let available = source.fill_buf().map_err(decoding)?.len();
        if available == 0 {
            return Err(Error::Damaged);
        }
        let used = usize::try_from(bytes).map_or(available, |bytes| available.min(bytes));
        source.consume(used);
        bytes -= used as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(number(b"0000644\0"), Some(0o644));
        assert_eq!(number(b"   644 \0"), Some(0o644));
        assert_eq!(number(b"\0\0\0\0"), Some(0));
        assert_eq!(number(&[0x80, 0, 0, 0, 1, 0, 0, 0, 0]), Some(1 << 32));
        assert_eq!(number(&[0x80, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]), Some(u64::MAX));
        assert_eq!(number(&[0x80, 1, 0, 0, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(number(&[0xff; 12]), None);
        assert_eq!(number(b"9"), None);
        assert_eq!(number(b"777777777777777777777777"), None);
    }

    #[test]
    fn properties() {
        let mut extra = Extra::default();
        read_properties(b"15 path=\xc3\xa4/b=c\n14 mtime=12.5\n11 size=77\n", &mut extra).unwrap();
        assert_eq!((extra.name.as_deref(), extra.modified, extra.size), (Some("ä/b=c"), Some(12), Some(77)));
        for bad in ["5", "x a=b\n", "99 a=b\n", "0 a=b\n", "2 a=b\n", "6 abc\n", "10 size=-1\n"] {
            assert!(read_properties(bad.as_bytes(), &mut Extra::default()).is_err(), "{bad}");
        }
    }
}
