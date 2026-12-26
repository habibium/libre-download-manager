//! Unpacks archives that come from strangers.
//!
//! Nothing gets out of the folder that the caller names, nothing is overwritten, and no archive may take
//! more room or memory than it is allowed. Whoever calls this deletes the folder if it fails.

mod folder;
mod seven;
mod stream;
mod tar;
mod zip;

use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::{error, fmt};

use folder::Folder;

/// What the caller knows better.
pub trait Host {
    /// A name for a single file or folder that does no harm on this system.
    fn clean(&self, name: &str) -> String;

    /// This file is complete.
    fn finished(&self, file: &File, path: &Path) -> io::Result<()>;

    /// So many bytes of the archive are used up. False ends it.
    fn goes_on(&self, position: u64) -> bool;
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Of everything that comes out.
    pub bytes: u64,
    /// Files, folders and links.
    pub entries: u64,
    /// For the dictionary of a decoder.
    pub memory: usize,
}

/// What came out of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    /// The folder that the caller named, or the one in it if the archive has nothing else at its top.
    pub root: PathBuf,
    pub bytes: u64,
    /// Links that lead out of the folder, devices and the like.
    pub left_out: u64,
}

/// The texts are fit for the user, and go on from "Not unpacked: ".
#[derive(Debug)]
pub enum Error {
    NotAnArchive,
    Rar,
    Encrypted,
    /// By a method, or with content, that this crate does not know.
    Unsupported(&'static str),
    Damaged,
    /// Names that would lead somewhere else.
    Unsafe,
    TooLarge,
    TooMany,
    NeedsMemory,
    /// [`Host::goes_on`] said so.
    Stopped,
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAnArchive => "this is not an archive that can be unpacked",
            Self::Rar => "RAR archives need another program",
            Self::Encrypted => "the archive needs a password",
            Self::Unsupported(what) => return write!(f, "the archive uses {what}, which is not supported"),
            Self::Damaged => "the archive is damaged",
            Self::Unsafe => "the archive wants to write outside of its folder",
            Self::TooLarge => "there is far more in the archive than its size allows for",
            Self::TooMany => "there are far too many files in the archive",
            Self::NeedsMemory => "the archive needs too much memory",
            Self::Stopped => "it was stopped",
            Self::Io(error) => return error.fmt(f),
        })
    }
}

impl error::Error for Error {}

/// Without the dots. The longer ones come first.
const ENDINGS: [&str; 17] = [
    "tar.bz2", "tar.zst", "tar.gz", "tar.xz", "tzst", "tbz2", "tgz", "tbz", "txz", "tar", "zip", "bz2",
    "zst", "7z", "gz", "xz", "rar",
];

/// The name without its ending, for the folder, and the ending in lower case.
fn split(name: &str) -> Option<(&str, &'static str)> {
    ENDINGS.into_iter().find_map(|ending| {
        let at = name.len().checked_sub(ending.len() + 1)?;
        let stem = name.get(..at).filter(|stem| !stem.is_empty())?;
        let end = name[at..].strip_prefix('.')?;
        end.eq_ignore_ascii_case(ending).then_some((stem, ending))
    })
}

/// Whether a file with this name is worth a try. Many other files are ZIP archives inside.
pub fn is_archive(name: &str) -> bool {
    split(name).is_some_and(|(_, ending)| ending != "rar")
}

pub fn is_rar(name: &str) -> bool {
    split(name).is_some_and(|(_, ending)| ending == "rar")
}

/// "photos.tar.gz" becomes "photos".
pub fn folder_name(name: &str) -> &str {
    split(name).map_or(name, |(stem, _)| stem)
}

/// Unpacks into a folder that exists, is empty, and is changed by nobody else. Blocks.
pub fn unpack(archive: &Path, into: &Path, limits: Limits, host: &dyn Host) -> Result<Content, Error> {
    let is_stopped = Cell::new(false);
    let result = File::open(archive)
        .map_err(Error::Io)
        .and_then(|file| unpack_file(file, archive, Folder::new(into, limits, host, &is_stopped)));
    match result {
        // The decoders only see that reading has failed.
        Err(_) if is_stopped.get() => Err(Error::Stopped),
        result => result,
    }
}

fn unpack_file(mut file: File, archive: &Path, mut folder: Folder<'_>) -> Result<Content, Error> {
    let mut start = [0; tar::BLOCK];
    let length = read_up_to(&mut file, &mut start).map_err(Error::Io)?;
    file.seek(SeekFrom::Start(0)).map_err(Error::Io)?;
    let start = &start[..length];
    let source = Meter { file, position: 0, read: 0, host: folder.host, is_stopped: folder.is_stopped };
    match start {
        [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] | [b'P', b'K', 7, 8, ..] => {
            zip::unpack(source, &mut folder)?;
        }
        [b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c, ..] => seven::unpack(source, &mut folder)?,
        [b'R', b'a', b'r', b'!', 0x1a, 0x07, ..] => return Err(Error::Rar),
        _ if tar::is_header(start) => tar::unpack(&mut BufReader::new(source), &mut folder)?,
        _ => {
            let name = archive.file_name().unwrap_or_default().to_string_lossy();
            let method = stream::Method::of(start).ok_or(Error::NotAnArchive)?;
            stream::unpack(source, method, &name, &mut folder)?;
        }
    }
    folder.finish()
}

/// Fills as much of `buffer` as there is.
fn read_up_to(source: &mut dyn Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut length = 0;
    while length < buffer.len() {
        match source.read(&mut buffer[length..]) {
            Ok(0) => break,
            Ok(read) => length += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(length)
}

/// The archive, with somebody watching how far it is.
struct Meter<'a> {
    file: File,
    position: u64,
    read: u64,
    host: &'a dyn Host,
    is_stopped: &'a Cell<bool>,
}

impl Read for Meter<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if !self.host.goes_on(self.read) {
            self.is_stopped.set(true);
            return Err(io::Error::other(Error::Stopped));
        }
        let read = self.file.read(buffer)?;
        self.position += read as u64;
        // What is read twice, such as a table at the end, must not count twice.
        self.read = self.read.max(self.position);
        Ok(read)
    }
}

impl Seek for Meter<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.position = self.file.seek(to)?;
        Ok(self.position)
    }
}

/// An error of a decoder: it cannot make sense of what it reads, unless the drive is to blame.
fn decoding(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::OutOfMemory => Error::NeedsMemory,
        _ if error.raw_os_error().is_some() => Error::Io(error),
        _ => match error.downcast::<Error>() {
            Ok(own) => own,
            Err(_) => Error::Damaged,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_archives() {
        for (name, folder) in [
            ("a.zip", "a"),
            ("A.B.TAR.GZ", "A.B"),
            ("a.tar.zst", "a"),
            ("a.tgz", "a"),
            ("notes.txt.gz", "notes.txt"),
            ("ä.7z", "ä"),
        ] {
            assert!(is_archive(name), "{name}");
            assert_eq!(folder_name(name), folder);
        }
        for name in ["a.jar", "a.apk", "a.docx", ".zip", "zip", "", "a.rar", "a.iso", "€€"] {
            assert!(!is_archive(name), "{name}");
        }
        assert!(is_rar("a.part1.RAR") && !is_rar("a.zip"));
    }
}
