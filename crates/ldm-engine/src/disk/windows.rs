use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::{Duration, Instant};
use std::{ptr, thread};

use ldm_windows::check;
use ldm_windows::text::wide_path;
use url::Url;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_HIDDEN, FILE_ID_INFO, FileIdInfo, GetDiskFreeSpaceExW,
    GetFileInformationByHandle, GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, SetFileAttributesW,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FILE_ALLOCATED_RANGE_BUFFER, FILE_SET_SPARSE_BUFFER, FSCTL_QUERY_ALLOCATED_RANGES, FSCTL_SET_SPARSE,
};
use windows_sys::Win32::System::SystemServices::FILE_NAMED_STREAMS;

use super::Identity;

/// Virus scanners and the search index open new files for a moment.
const PATIENCE: Duration = Duration::from_secs(1);

/// Only the name begins with a dot otherwise, which means nothing here.
pub fn hide(path: &Path) {
    if let Ok(path) = wide_path(path) {
        // SAFETY: a string that ends in zero.
        unsafe { SetFileAttributesW(path.as_ptr(), FILE_ATTRIBUTE_HIDDEN) };
    }
}

pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    move_file(from, to, MOVEFILE_WRITE_THROUGH)
}

pub fn replace(from: &Path, to: &Path) -> io::Result<()> {
    move_file(from, to, MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING)
}

fn move_file(from: &Path, to: &Path, flags: u32) -> io::Result<()> {
    let (from, to) = (wide_path(from)?, wide_path(to)?);
    let deadline = Instant::now() + PATIENCE;
    loop {
        // SAFETY: both paths end with a zero.
        let moved = check(unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) });
        let blocked = moved.as_ref().is_err_and(|error| {
            [ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION]
                .iter()
                .any(|&code| error.raw_os_error() == Some(code as i32))
        });
        if !blocked || Instant::now() >= deadline {
            return moved;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// The time of creation would not do: Windows gives a new file that of a deleted one with the same name.
pub fn identity(file: &File) -> io::Result<Identity> {
    let mut found = FILE_ID_INFO::default();
    let size = size_of::<FILE_ID_INFO>() as u32;
    // SAFETY: the handle is open, and the buffer has the size that is given.
    let result = check(unsafe {
        GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo, (&raw mut found).cast(), size)
    });
    if result.is_ok() {
        return Ok((found.VolumeSerialNumber, u128::from_le_bytes(found.FileId.Identifier)));
    }
    // Memory cards and some network drives only know the older question.
    let mut found = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open.
    check(unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut found) })?;
    let number = u64::from(found.nFileIndexHigh) << 32 | u64::from(found.nFileIndexLow);
    Ok((found.dwVolumeSerialNumber.into(), number.into()))
}

pub fn identity_at(path: &Path) -> io::Result<Identity> {
    // Without asking for any access, so that nobody is in the way.
    identity(&OpenOptions::new().access_mode(0).open(path)?)
}

pub fn free_space(directory: &Path) -> io::Result<u64> {
    let (directory, mut free) = (wide_path(directory)?, 0);
    // SAFETY: the path ends with a zero, and what nobody wants to know may be null.
    unsafe { check(GetDiskFreeSpaceExW(directory.as_ptr(), &mut free, ptr::null_mut(), ptr::null_mut()))? };
    Ok(free)
}

/// Without this, writing the last segment would first fill everything before it with zeros,
/// which takes as long as writing the whole file. Not every file system can do it.
pub fn allow_holes(file: &File) {
    let _ = set_sparse(file, true);
}

/// Windows refuses to mount disk images that are marked as sparse.
fn forget_holes(file: &File) -> io::Result<()> {
    if file.metadata()?.len() == 0 || is_fully_allocated(file)? { set_sparse(file, false) } else { Ok(()) }
}

fn set_sparse(file: &File, sparse: bool) -> io::Result<()> {
    let request = FILE_SET_SPARSE_BUFFER { SetSparse: sparse };
    control(file, FSCTL_SET_SPARSE, &request, None::<&mut ()>).map(|_| ())
}

fn is_fully_allocated(file: &File) -> io::Result<bool> {
    let whole = FILE_ALLOCATED_RANGE_BUFFER { FileOffset: 0, Length: file.metadata()?.len() as i64 };
    let mut first = FILE_ALLOCATED_RANGE_BUFFER::default();
    let written = control(file, FSCTL_QUERY_ALLOCATED_RANGES, &whole, Some(&mut first))?;
    Ok(written > 0 && first.FileOffset == 0 && first.Length >= whole.Length)
}

fn control<I, O>(file: &File, code: u32, input: &I, output: Option<&mut O>) -> io::Result<u32> {
    let (output, output_size) = match output {
        Some(output) => (ptr::from_mut(output).cast::<c_void>(), size_of::<O>() as u32),
        None => (ptr::null_mut(), 0),
    };
    let mut written = 0;
    // SAFETY: both buffers are as large as stated.
    unsafe {
        check(DeviceIoControl(
            file.as_raw_handle(),
            code,
            ptr::from_ref(input).cast(),
            size_of::<I>() as u32,
            output,
            output_size,
            &mut written,
            ptr::null_mut(),
        ))?;
    }
    Ok(written)
}

/// None of this is worth losing a finished download for: FAT drives know neither holes nor
/// the mark of the web.
pub fn finalize(file: &File, path: &Path, url: &str, referrer: Option<&str>) {
    let _ = forget_holes(file);
    if has_streams(file) {
        let _ = write_mark(path, &mark_of_the_web(url, referrer));
    }
}

fn has_streams(file: &File) -> bool {
    let (mut features, nothing, unknown) = (0, ptr::null_mut(), ptr::null_mut());
    // SAFETY: what nobody wants to know may be null.
    let known = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            nothing,
            0,
            unknown,
            unknown,
            &mut features,
            nothing,
            0,
        )
    };
    known != 0 && features & FILE_NAMED_STREAMS != 0
}

fn write_mark(path: &Path, mark: &str) -> io::Result<()> {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let mut stream = File::create(stream)?;
    stream.write_all(mark.as_bytes())
}

/// Tells Windows that the file comes from the internet, as a browser would. SmartScreen and
/// Office check files that have this mark.
fn mark_of_the_web(url: &str, referrer: Option<&str>) -> String {
    let mut mark = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
    if let Some(referrer) = referrer.and_then(without_secrets) {
        mark.push_str(&format!("ReferrerUrl={referrer}\r\n"));
    }
    if let Some(url) = without_secrets(url) {
        mark.push_str(&format!("HostUrl={url}\r\n"));
    }
    mark
}

/// Other programs can read the mark, and it travels with the file.
fn without_secrets(url: &str) -> Option<String> {
    let mut url = Url::parse(url).ok().filter(|url| matches!(url.scheme(), "http" | "https"))?;
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    url.set_query(None);
    url.set_fragment(None);
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_keeps_no_secrets() {
        let url = "https://me:pw@example.com:8443/a%20b.zip?token=x#y";
        assert_eq!(
            mark_of_the_web(url, Some("https://example.com/page?session=x")),
            "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://example.com/page\r\n\
             HostUrl=https://example.com:8443/a%20b.zip\r\n"
        );
        assert_eq!(mark_of_the_web("nonsense", Some("file:///C:/a")), "[ZoneTransfer]\r\nZoneId=3\r\n");
    }

    #[test]
    fn moving_replaces_only_when_asked_to() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name| dir.path().join(name);
        std::fs::write(path("a"), "a").unwrap();
        std::fs::write(path("b"), "b").unwrap();
        assert_eq!(rename_new(&path("a"), &path("b")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        replace(&path("a"), &path("b")).unwrap();
        assert_eq!(std::fs::read(path("b")).unwrap(), b"a");
        rename_new(&path("b"), &path("c")).unwrap();
        assert!(!path("b").exists());
    }
}
