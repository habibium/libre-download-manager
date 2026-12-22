//! The partial file and its way to the final name.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use crate::filename;

const MAX_NUMBER: u32 = 9999;

pub(crate) fn part_name(name: &str) -> String {
    format!("{name}.part")
}

/// The first number, starting at `from`, for which neither the final nor the
/// partial file exists. Creates the folder if necessary.
pub(crate) fn free_number(directory: &Path, wanted: &str, from: u32) -> io::Result<u32> {
    fs::create_dir_all(directory)?;
    let exists = |name: &str| directory.join(name).symlink_metadata().is_ok();
    (from..=MAX_NUMBER)
        .find(|&number| {
            let name = filename::numbered(wanted, number);
            !exists(&name) && !exists(&part_name(&name))
        })
        .ok_or_else(|| io::Error::other("there are too many files with this name"))
}

/// Fails if something with this name exists, even a dangling link.
pub(crate) fn create(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

pub(crate) fn open_part(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).open(path)
}

/// Renames without ever replacing an existing file.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;

        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            // Not every file system can do this.
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {}
            result => return Ok(result?),
        }
    }
    // Claim the name first; what `rename` then replaces is our own empty file.
    create(to)?;
    fs::rename(from, to).inspect_err(|_| {
        let _ = fs::remove_file(to);
    })
}

/// Returns once the file survives a power failure.
pub(crate) fn sync(file: &File) -> io::Result<()> {
    or_plain_sync(file, file.sync_all())
}

/// Like `sync`, but without metadata that is not needed to read the content.
pub(crate) fn sync_data(file: &File) -> io::Result<()> {
    or_plain_sync(file, file.sync_data())
}

/// On Apple systems the standard library also empties the cache of the drive, which `fsync` leaves
/// alone. Network drives, among others, refuse that.
#[cfg_attr(not(target_vendor = "apple"), expect(unused_variables))]
fn or_plain_sync(file: &File, result: io::Result<()>) -> io::Result<()> {
    #[cfg(target_vendor = "apple")]
    if let Err(error) = &result {
        use rustix::io::Errno;

        if matches!(Errno::from_io_error(error), Some(Errno::NOTSUP | Errno::NOTTY | Errno::INVAL)) {
            return Ok(rustix::fs::fsync(file)?);
        }
    }
    result
}

/// Makes a rename survive a power failure.
pub(crate) fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if let Some(directory) = path.parent() {
        match sync(&File::open(directory)?) {
            // Not every file system can sync a directory.
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => {}
            result => return result,
        }
    }
    Ok(())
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
