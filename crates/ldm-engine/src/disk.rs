//! The partial file and its way to the final name.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use crate::filename;

const MAX_NUMBER: u32 = 9999;

/// Creates a partial file for `wanted` whose final name is free as well.
/// Returns the final name, the partial name and the open file.
pub(crate) fn create_part(directory: &Path, wanted: &str) -> io::Result<(String, String, File)> {
    fs::create_dir_all(directory)?;
    for number in 0..=MAX_NUMBER {
        let name = filename::numbered(wanted, number);
        if directory.join(&name).symlink_metadata().is_ok() {
            continue;
        }
        let part = format!("{name}.part");
        match OpenOptions::new().write(true).create_new(true).open(directory.join(&part)) {
            Ok(file) => return Ok((name, part, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "too many files with this name"))
}

pub(crate) fn open_part(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).open(path)
}

/// Gives the partial file its final name, or a numbered one if that is taken by now.
pub(crate) fn publish(part: &Path, directory: &Path, wanted: &str) -> io::Result<String> {
    for number in 0..=MAX_NUMBER {
        let name = filename::numbered(wanted, number);
        let target = directory.join(&name);
        // `rename` replaces its target, so claim the name first. What gets
        // replaced is then our own empty file.
        match OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(_) => {
                return fs::rename(part, &target).map(|()| name).inspect_err(|_| {
                    let _ = fs::remove_file(&target);
                });
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "too many files with this name"))
}

#[cfg(unix)]
pub(crate) fn write_at(file: &File, bytes: &[u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, bytes, offset)
}

#[cfg(windows)]
pub(crate) fn write_at(file: &File, mut bytes: &[u8], mut offset: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        let written = std::os::windows::fs::FileExt::seek_write(file, bytes, offset)?;
        if written == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        bytes = &bytes[written..];
        offset += written as u64;
    }
    Ok(())
}
