//! ZIP archives. Only the table at the end counts, as in all common programs.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

use crc32fast::Hasher;
use deflate64::Deflate64Decoder;
use flate2::bufread::DeflateDecoder;
use lzma_rust2::{LzmaReader, lzma_get_memory_usage_by_props};

use crate::folder::{Folder, Traits};
use crate::stream::Method;
use crate::{Error, Meter, decoding, read_up_to};

const END: &[u8] = b"PK\x05\x06";
const END_LENGTH: usize = 22;
const LARGE_END_POINTER: &[u8] = b"PK\x06\x07";
const LARGE_END_POINTER_LENGTH: usize = 20;
const LARGE_END: &[u8] = b"PK\x06\x06";
const LARGE_END_LENGTH: usize = 56;
const ENTRY: &[u8] = b"PK\x01\x02";
const ENTRY_LENGTH: usize = 46;
const SIGNATURE: &[u8] = b"PK\x05\x05";
const LOCAL: &[u8] = b"PK\x03\x04";
const LOCAL_LENGTH: usize = 30;
const MAX_COMMENT: usize = 0xffff;
/// Hundreds of thousands of entries fit.
const MAX_TABLE: u64 = 128 * 1024 * 1024;

const IS_ENCRYPTED: u16 = 1;
const HAS_UTF8: u16 = 1 << 11;
const HIDES_TABLE: u16 = 1 << 13;
/// The method of WinZip for encrypted files.
const AES: u16 = 99;
/// Systems whose permissions are in the attributes.
const UNIX: [u8; 2] = [3, 19];
const MAX_TARGET: u64 = 4096;
const BUFFER: usize = 128 * 1024;

/// What old programs mean by the bytes from 128 on.
const CP437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

struct Entry {
    name: String,
    method: u16,
    checksum: u32,
    packed: u64,
    size: u64,
    /// Of its local header.
    offset: u64,
    /// As on Unix, or 0.
    mode: u32,
    is_folder: bool,
    modified: Option<i64>,
}

pub fn unpack(mut source: Meter<'_>, folder: &mut Folder<'_>) -> Result<(), Error> {
    let table = read_table(&mut source, folder)?;
    let total = table.entries.iter().fold(0, |total: u64, entry| total.saturating_add(entry.size));
    folder.expect(table.entries.len() as u64, total)?;
    let mut end = 0;
    for entry in &table.entries {
        if entry.offset < end {
            // The same data many times, which makes a small file swell without a limit.
            return Err(Error::Damaged);
        }
        let mut local = [0; LOCAL_LENGTH];
        source.seek(SeekFrom::Start(entry.offset)).map_err(decoding)?;
        source.read_exact(&mut local).map_err(decoding)?;
        if !local.starts_with(LOCAL) {
            return Err(Error::Damaged);
        }
        let start = entry.offset
            + LOCAL_LENGTH as u64
            + u64::from(u16_at(&local, 26))
            + u64::from(u16_at(&local, 28));
        end = start.checked_add(entry.packed).filter(|end| *end <= table.start).ok_or(Error::Damaged)?;
        // Added by the archiver of macOS for its own use.
        if entry.name.starts_with("__MACOSX/") {
            continue;
        }
        if entry.is_folder {
            folder.add_folder(&entry.name)?;
            continue;
        }
        source.seek(SeekFrom::Start(start)).map_err(decoding)?;
        let packed = BufReader::with_capacity(BUFFER, (&mut source).take(entry.packed));
        add(entry, packed, folder)?;
    }
    Ok(())
}

fn add<'a>(entry: &Entry, packed: impl BufRead + 'a, folder: &mut Folder<'_>) -> Result<(), Error> {
    let content = decoder(entry, packed, folder.memory())?;
    let mut content = Checked { content, hasher: Hasher::new(), expected: entry.checksum };
    if entry.mode & 0o170_000 == 0o120_000 {
        if entry.size > MAX_TARGET {
            folder.leave_out();
            return folder.count_entry();
        }
        let mut target = Vec::new();
        content.by_ref().take(MAX_TARGET + 1).read_to_end(&mut target).map_err(decoding)?;
        return folder.add_link(&entry.name, &String::from_utf8_lossy(&target));
    }
    let traits = Traits { is_executable: entry.mode & 0o111 != 0, modified: entry.modified };
    folder.add_file(&entry.name, traits, Some(entry.size), &mut content)
}

fn decoder<'a>(
    entry: &Entry,
    mut packed: impl BufRead + 'a,
    memory: usize,
) -> Result<Box<dyn Read + 'a>, Error> {
    Ok(match entry.method {
        0 => Box::new(packed),
        8 => Box::new(DeflateDecoder::new(packed)),
        9 => Box::new(Deflate64Decoder::with_buffer(packed)),
        12 => Method::Bzip2.decoder(packed, memory, None),
        14 => {
            // The version, the length of what follows, and the properties.
            let mut head = [0; 9];
            packed.read_exact(&mut head).map_err(decoding)?;
            let (properties, dictionary) = (head[4], u32_at(&head, 5));
            let needed = lzma_get_memory_usage_by_props(dictionary, properties).map_err(decoding)?;
            if needed as usize > memory / 1024 {
                return Err(Error::NeedsMemory);
            }
            let reader = LzmaReader::new_with_props(packed, entry.size, properties, dictionary, None);
            Box::new(reader.map_err(decoding)?)
        }
        93 => Method::Zstd.decoder(packed, memory, None),
        95 => Method::Xz.decoder(packed, memory, None),
        _ => return Err(Error::Unsupported("a method of compression")),
    })
}

/// Fails at the end if it was not what the archive promises.
struct Checked<R> {
    content: R,
    hasher: Hasher,
    expected: u32,
}

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.content.read(buffer)?;
        self.hasher.update(&buffer[..read]);
        if read == 0 && !buffer.is_empty() && self.hasher.clone().finalize() != self.expected {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(read)
    }
}

struct Table {
    /// In the order of their data.
    entries: Vec<Entry>,
    /// Where all data ends.
    start: u64,
}

fn read_table(source: &mut Meter<'_>, folder: &mut Folder<'_>) -> Result<Table, Error> {
    let length = source.file.metadata().map_err(Error::Io)?.len();
    let tail_length = length.min((END_LENGTH + LARGE_END_POINTER_LENGTH + MAX_COMMENT) as u64);
    let tail_start = length - tail_length;
    // Not through `source`, which would count the whole archive as done.
    let mut read = |offset: u64, length: u64| -> Result<Vec<u8>, Error> {
        let mut content = vec![0; usize::try_from(length).map_err(|_| Error::NeedsMemory)?];
        source.file.seek(SeekFrom::Start(offset)).map_err(Error::Io)?;
        let found = read_up_to(&mut source.file, &mut content).map_err(Error::Io)?;
        if found == content.len() { Ok(content) } else { Err(Error::Damaged) }
    };
    let tail = read(tail_start, tail_length)?;
    let position = find_end(&tail).ok_or(Error::Damaged)?;
    let end = &tail[position..];
    let has_more = END_LENGTH + usize::from(u16_at(end, 20)) != end.len();
    let mut table_end = tail_start + position as u64;
    let mut disks = (u32::from(u16_at(end, 4)), u32::from(u16_at(end, 6)));
    let mut count = u64::from(u16_at(end, 10));
    let mut size = u64::from(u32_at(end, 12));
    let mut offset = u64::from(u32_at(end, 16));
    let pointer = position.checked_sub(LARGE_END_POINTER_LENGTH).map(|start| &tail[start..position]);
    // Without the large end, the number has 16 bits, and programs write what remains of a larger one.
    let mut countable = 1 << 16;
    if let Some(pointer) = pointer.filter(|pointer| pointer.starts_with(LARGE_END_POINTER)) {
        // Something may stand in front of the archive, so it is also looked for right before this.
        let before = table_end - LARGE_END_POINTER_LENGTH as u64;
        let places = [Some(u64_at(pointer, 8)), before.checked_sub(LARGE_END_LENGTH as u64)];
        let large = places.into_iter().flatten().find_map(|place| {
            let content = read(place, LARGE_END_LENGTH as u64).ok()?;
            content.starts_with(LARGE_END).then_some((place, content))
        });
        let (place, large) = large.ok_or(Error::Damaged)?;
        table_end = place;
        disks = (u32_at(&large, 16), u32_at(&large, 20));
        (count, countable) = (u64_at(&large, 32), u64::MAX);
        size = u64_at(&large, 40);
        offset = u64_at(&large, 48);
    }
    if disks != (0, 0) {
        return Err(Error::Unsupported("several parts"));
    }
    if size > MAX_TABLE {
        return Err(Error::TooMany);
    }
    folder.expect(count, 0)?;
    let start = table_end.checked_sub(size).ok_or(Error::Damaged)?;
    // All places are counted from the beginning of the archive, not of the file.
    let shift = start.checked_sub(offset).ok_or(Error::Damaged)?;
    let table = read(start, size)?;
    let mut entries = Vec::new();
    let mut rest = table.as_slice();
    while rest.starts_with(ENTRY) {
        let (mut entry, length) = read_entry(rest)?;
        entry.offset = entry.offset.checked_add(shift).ok_or(Error::Damaged)?;
        entries.push(entry);
        folder.expect(entries.len() as u64, 0)?;
        rest = &rest[length..];
    }
    if entries.len() as u64 % countable != count % countable {
        return Err(Error::Damaged);
    }
    // Another archive in front of this one or behind it, for example. Only a signature may follow the table.
    if has_more || shift > 0 || !rest.is_empty() && !rest.starts_with(SIGNATURE) {
        folder.leave_out();
    }
    entries.sort_by_key(|entry| entry.offset);
    source.seek(SeekFrom::Start(0)).map_err(Error::Io)?;
    Ok(Table { entries, start })
}

/// From the back, because a comment follows. Its length has to fit, unless somebody has added something.
fn find_end(tail: &[u8]) -> Option<usize> {
    let mut any = None;
    for position in (0..=tail.len().checked_sub(END_LENGTH)?).rev() {
        if tail[position..].starts_with(END) {
            if position + END_LENGTH + usize::from(u16_at(tail, position + 20)) == tail.len() {
                return Some(position);
            }
            any = any.or(Some(position));
        }
    }
    any
}

/// Also returns how long it is.
fn read_entry(table: &[u8]) -> Result<(Entry, usize), Error> {
    let head = table.get(..ENTRY_LENGTH).filter(|head| head.starts_with(ENTRY)).ok_or(Error::Damaged)?;
    let flags = u16_at(head, 8);
    let method = u16_at(head, 10);
    if flags & (IS_ENCRYPTED | HIDES_TABLE) != 0 || method == AES {
        return Err(Error::Encrypted);
    }
    let name_end = ENTRY_LENGTH + usize::from(u16_at(head, 28));
    let extra_end = name_end + usize::from(u16_at(head, 30));
    let end = extra_end + usize::from(u16_at(head, 32));
    let name = table.get(ENTRY_LENGTH..name_end).ok_or(Error::Damaged)?;
    let extra = table.get(name_end..extra_end).ok_or(Error::Damaged)?;
    if table.len() < end {
        return Err(Error::Damaged);
    }
    let attributes = u32_at(head, 38);
    let mode = if UNIX.contains(&head[5]) { attributes >> 16 } else { 0 };
    let mut entry = Entry {
        name: decode_name(name, flags & HAS_UTF8 != 0),
        method,
        checksum: u32_at(head, 16),
        packed: u64::from(u32_at(head, 20)),
        size: u64::from(u32_at(head, 24)),
        offset: u64::from(u32_at(head, 42)),
        mode,
        is_folder: false,
        modified: None,
    };
    read_extra(extra, name, &mut entry)?;
    entry.name = entry.name.replace('\\', "/");
    entry.is_folder = entry.name.ends_with('/') || mode & 0o170_000 == 0o040_000;
    Ok((entry, end))
}

fn decode_name(name: &[u8], is_utf8: bool) -> String {
    match std::str::from_utf8(name) {
        Ok(name) => name.to_owned(),
        Err(_) if is_utf8 => String::from_utf8_lossy(name).into_owned(),
        Err(_) => {
            let decode = |byte: &u8| match byte.checked_sub(128) {
                Some(index) => CP437.chars().nth(index.into()).unwrap_or('_'),
                None => char::from(*byte),
            };
            name.iter().map(decode).collect()
        }
    }
}

/// Values that do not fit into their old fields, the time, and the name in Unicode.
fn read_extra(mut extra: &[u8], raw_name: &[u8], entry: &mut Entry) -> Result<(), Error> {
    while extra.len() >= 4 {
        let (kind, length) = (u16_at(extra, 0), usize::from(u16_at(extra, 2)));
        // Some programs fill the end with something else.
        let Some(mut field) = extra.get(4..4 + length) else { return Ok(()) };
        extra = &extra[4 + length..];
        match kind {
            0x0001 => {
                for value in [&mut entry.size, &mut entry.packed, &mut entry.offset] {
                    if *value == u64::from(u32::MAX) {
                        *value = field.get(..8).map(|_| u64_at(field, 0)).ok_or(Error::Damaged)?;
                        field = &field[8..];
                    }
                }
            }
            0x5455 if field.len() >= 5 && field[0] & 1 != 0 => {
                entry.modified = Some(i64::from(u32_at(field, 1).cast_signed()));
            }
            0x7075 if field.len() > 5 && field[0] == 1 => {
                let mut hasher = Hasher::new();
                hasher.update(raw_name);
                if hasher.finalize() == u32_at(field, 1)
                    && let Ok(name) = std::str::from_utf8(&field[5..])
                {
                    entry.name = name.to_owned();
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn bytes_at<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes.get(at..).and_then(|bytes| bytes.first_chunk()).copied().unwrap_or([0; N])
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes_at(bytes, at))
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes_at(bytes, at))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes_at(bytes, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_old_programs() {
        assert_eq!(CP437.chars().count(), 128);
        assert_eq!(decode_name(b"gr\x81n.txt", false), "grün.txt");
        assert_eq!(decode_name("grün.txt".as_bytes(), false), "grün.txt");
        assert_eq!(decode_name(b"\xff\x81", true), "\u{fffd}\u{fffd}");
    }

    #[test]
    fn the_end_is_found() {
        let mut tail = b"xPK\x05\x06xxxxxxxxxxxxxxxx\x03\x00abc".to_vec();
        assert_eq!(find_end(&tail), Some(1));
        tail.extend(b"more");
        assert_eq!(find_end(&tail), Some(1));
        assert_eq!(find_end(b"PK\x05\x06"), None);
        assert_eq!(find_end(&[0; 100]), None);
    }
}
