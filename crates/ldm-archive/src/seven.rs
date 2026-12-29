//! 7z archives, through `sevenz-rust2`.

use std::io::{self, Read, Seek, SeekFrom};

use sevenz_rust2::{ArchiveEntry, ArchiveReader, EncoderMethod, Password};

use crate::folder::{Folder, Traits};
use crate::{Error, Meter, decoding, read_up_to};

/// Set by programs on Unix, whose permissions then are in the upper half.
const HAS_UNIX_MODE: u32 = 0x8000;
const REPARSE_POINT: u32 = 0x400;
const MAX_TARGET: u64 = 4096;
/// Its first part tells where the table is.
const START: usize = 32;

pub fn unpack(mut source: Meter<'_>, folder: &mut Folder<'_>) -> Result<(), Error> {
    if has_more(&mut source).map_err(Error::Io)? {
        folder.leave_out();
    }
    let kilobytes = folder.memory() / 1024;
    let mut reader =
        ArchiveReader::new_with_memory_limit(source, Password::empty(), kilobytes).map_err(translated)?;
    let archive = reader.archive();
    let coders = archive.blocks.iter().flat_map(|block| &block.coders);
    if coders.into_iter().any(|coder| coder.encoder_method_id() == EncoderMethod::ID_AES256_SHA256) {
        return Err(Error::Encrypted);
    }
    let total = archive.files.iter().fold(0, |total: u64, file| total.saturating_add(file.size()));
    folder.expect(archive.files.len() as u64, total)?;
    let mut failure = None;
    let result = reader.for_each_entries(|entry, content| {
        add(entry, content, folder).map(|()| true).map_err(|error| {
            failure = Some(error);
            sevenz_rust2::Error::Other("".into())
        })
    });
    match (failure, result) {
        (Some(error), _) => Err(error),
        (None, result) => result.map_err(translated),
    }
}

/// Whether anything follows the table at the end, such as another archive.
fn has_more(source: &mut Meter<'_>) -> io::Result<bool> {
    let mut start = [0; START];
    let length = read_up_to(source, &mut start)?;
    let number = |at: usize| u64::from_le_bytes(start[at..at + 8].try_into().unwrap_or_default());
    let end = (START as u64).checked_add(number(12)).and_then(|table| table.checked_add(number(20)));
    let has_more =
        end.is_some_and(|end| length == START && source.file.metadata().is_ok_and(|f| f.len() > end));
    source.seek(SeekFrom::Start(0))?;
    Ok(has_more)
}

fn add(entry: &ArchiveEntry, content: &mut dyn Read, folder: &mut Folder<'_>) -> Result<(), Error> {
    let name = entry.name().replace('\\', "/");
    let attributes = entry.windows_attributes();
    let mode = if attributes & HAS_UNIX_MODE != 0 { attributes >> 16 } else { 0 };
    let is_link = mode & 0o170_000 == 0o120_000;
    if entry.is_directory() {
        return folder.add_folder(&name);
    }
    if entry.is_anti_item()
        || (attributes & REPARSE_POINT != 0 && !is_link)
        || entry.size() > MAX_TARGET && is_link
    {
        folder.leave_out();
        return folder.count_entry();
    }
    if is_link {
        let mut target = vec![0; entry.size() as usize];
        let length = read_up_to(content, &mut target).map_err(decoding)?;
        return folder.add_link(&name, &String::from_utf8_lossy(&target[..length]));
    }
    let traits = Traits { is_executable: mode & 0o111 != 0, modified: modified(entry) };
    folder.add_file(&name, traits, Some(entry.size()), content)
}

/// In steps of 100 nanoseconds since 1601.
fn modified(entry: &ArchiveEntry) -> Option<i64> {
    let time = u64::from(entry.last_modified_date());
    (time > 0).then(|| (time / 10_000_000) as i64 - 11_644_473_600)
}

fn translated(error: sevenz_rust2::Error) -> Error {
    use sevenz_rust2::Error as Theirs;

    match error {
        Theirs::PasswordRequired | Theirs::MaybeBadPassword(_) => Error::Encrypted,
        // The table itself may be encrypted.
        Theirs::UnsupportedCompressionMethod(name) if name.contains("AES") => Error::Encrypted,
        Theirs::UnsupportedCompressionMethod(_) | Theirs::Unsupported(_) | Theirs::ExternalUnsupported => {
            Error::Unsupported("a method of compression")
        }
        Theirs::MaxMemLimited { .. } => Error::NeedsMemory,
        Theirs::Io(error, _) | Theirs::FileOpen(error, _) => decoding(error),
        _ => Error::Damaged,
    }
}
