//! The partial file and its way to the final name.

#[cfg(windows)]
mod windows;

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;

use crate::filename;

const MAX_NUMBER: u32 = 9999;
/// Windows tells only readers which parts of a file are allocated.
const READ: bool = cfg!(windows);

pub fn part_name(name: &str) -> String {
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
    let file = OpenOptions::new().read(READ).write(true).create_new(true).open(path)?;
    #[cfg(windows)]
    windows::allow_holes(&file);
    Ok(file)
}

/// For somebody who keeps track of several partial files. Creates folders and file if necessary.
pub fn open_or_create(path: &Path, length: u64) -> io::Result<File> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    if file.metadata()?.len() != length {
        #[cfg(windows)]
        windows::allow_holes(&file);
        file.set_len(length)?;
    }
    Ok(file)
}

/// The drive and the number of the file on it. Stays the same under another name, while a new file
/// with the old name gets another one.
pub type Identity = (u64, u128);

#[cfg(unix)]
pub fn identity(file: &File) -> io::Result<Identity> {
    file.metadata().map(|found| identity_of(&found))
}

/// Of whatever has this name now.
#[cfg(unix)]
pub fn identity_at(path: &Path) -> io::Result<Identity> {
    fs::metadata(path).map(|found| identity_of(&found))
}

#[cfg(unix)]
fn identity_of(file: &fs::Metadata) -> Identity {
    use std::os::unix::fs::MetadataExt;
    (file.dev(), file.ino().into())
}

#[cfg(windows)]
pub use windows::{identity, identity_at};

#[cfg(unix)]
pub fn read_at(file: &File, bytes: &mut [u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, bytes, offset)
}

#[cfg(windows)]
pub fn read_at(file: &File, mut bytes: &mut [u8], mut offset: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        let read = std::os::windows::fs::FileExt::seek_read(file, bytes, offset)?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        bytes = &mut bytes[read..];
        offset += read as u64;
    }
    Ok(())
}

pub(crate) fn open_part(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(READ).write(true).open(path)
}

/// Fails if something with this name exists. Of no interest to the user, so out of sight.
pub(crate) fn create_hidden_folder(path: &Path) -> io::Result<()> {
    fs::create_dir(path)?;
    #[cfg(windows)]
    windows::hide(path);
    Ok(())
}

/// Renames without ever replacing an existing file.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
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
    #[cfg(windows)]
    return windows::rename_new(from, to);
    // Claim the name first; what `rename` then replaces is our own empty file.
    #[cfg(not(windows))]
    {
        create(to)?;
        fs::rename(from, to).inspect_err(|_| {
            let _ = fs::remove_file(to);
        })
    }
}

/// The same for a folder, on the same drive.
pub(crate) fn rename_folder_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;

        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {}
            result => return Ok(result?),
        }
    }
    #[cfg(windows)]
    return windows::rename_new(from, to);
    // Only an empty folder is ever replaced.
    #[cfg(not(windows))]
    {
        fs::create_dir(to)?;
        fs::rename(from, to).inspect_err(|_| {
            let _ = fs::remove_dir(to);
        })
    }
}

/// Puts a file in the place of another one, which exists until the very moment.
pub(crate) fn replace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    return windows::replace(from, to);
    #[cfg(not(windows))]
    fs::rename(from, to)
}

/// Returns once the whole file is safely on disk, marked as a download where browsers do that.
/// Not every drive can keep the mark, and the file is worth more than that.
#[cfg_attr(not(windows), expect(unused_variables))]
pub fn complete(file: &File, path: &Path, url: &str, referrer: Option<&str>) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let _ = crate::quarantine::apply(path);
    sync(file)?;
    #[cfg(windows)]
    windows::finalize(file, path, url, referrer);
    Ok(())
}

/// Only the mark.
#[cfg_attr(not(windows), expect(unused_variables))]
pub(crate) fn mark(file: &File, path: &Path, url: &str, referrer: Option<&str>) {
    #[cfg(target_os = "macos")]
    let _ = crate::quarantine::apply(path);
    #[cfg(windows)]
    windows::finalize(file, path, url, referrer);
}

/// Whether [`sync_all_of`] does it. Otherwise each file needs its own.
pub(crate) const SYNCS_ALL_AT_ONCE: bool = cfg!(target_os = "linux");

/// Everything on the drive of this folder, which is quicker than thousands of files one by one.
#[cfg_attr(not(target_os = "linux"), expect(unused_variables))]
pub(crate) fn sync_all_of(folder: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    rustix::fs::syncfs(File::open(folder)?)?;
    Ok(())
}

/// Returns once the file survives a power failure.
pub fn sync(file: &File) -> io::Result<()> {
    or_plain_sync(file, file.sync_all())
}

/// Like `sync`, but without metadata that is not needed to read the content.
pub fn sync_data(file: &File) -> io::Result<()> {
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

/// What the user may still fill on the drive of `directory`, which need not exist yet.
pub(crate) fn free_space(directory: &Path) -> io::Result<u64> {
    let existing = directory.ancestors().find(|path| path.is_dir()).ok_or(io::ErrorKind::NotFound)?;
    #[cfg(unix)]
    {
        let space = rustix::fs::statvfs(existing)?;
        Ok(space.f_bavail.saturating_mul(space.f_frsize))
    }
    #[cfg(windows)]
    windows::free_space(existing)
}

/// Makes a rename survive a power failure.
#[cfg(unix)]
pub fn sync_parent(path: &Path) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        match sync(&File::open(directory)?) {
            // Not every file system can sync a directory.
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => {}
            result => return result,
        }
    }
    Ok(())
}

/// Renaming itself does.
#[cfg(windows)]
pub fn sync_parent(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
pub fn write_at(file: &File, bytes: &[u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, bytes, offset)
}

#[cfg(windows)]
pub fn write_at(file: &File, mut bytes: &[u8], mut offset: u64) -> io::Result<()> {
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
