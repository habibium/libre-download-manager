//! Strings and paths as the system wants them.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, Prefix};

/// Ends with a zero.
pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// # Safety
///
/// `text` must point to a string that ends with a zero.
pub unsafe fn from_wide(text: *const u16) -> OsString {
    // SAFETY: promised by the caller; nothing is read beyond the zero.
    unsafe {
        let length = (0..).take_while(|&index| *text.add(index) != 0).count();
        OsString::from_wide(std::slice::from_raw_parts(text, length))
    }
}

/// For functions that get a path without the help of the standard library: lifts the limit
/// of 260 characters.
pub fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
    let path = std::path::absolute(path)?;
    let (prefix, skipped) = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(_) => (r"\\?\", 0),
            Prefix::UNC(..) => (r"\\?\UNC\", 2),
            _ => ("", 0),
        },
        _ => ("", 0),
    };
    Ok(prefix.encode_utf16().chain(path.as_os_str().encode_wide().skip(skipped)).chain([0]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_paths() {
        let convert = |path: &str| {
            let wide = wide_path(path.as_ref()).unwrap();
            String::from_utf16(wide.strip_suffix(&[0]).unwrap()).unwrap()
        };
        assert_eq!(convert(r"C:\a/b\..\c.txt"), r"\\?\C:\a\c.txt");
        assert_eq!(convert(r"\\server\share\a"), r"\\?\UNC\server\share\a");
        assert_eq!(convert(r"\\?\C:\a"), r"\\?\C:\a");
    }

    #[test]
    fn strings_round_trip() {
        // SAFETY: `wide` adds the zero.
        assert_eq!(unsafe { from_wide(wide("ä日").as_ptr()) }, "ä日");
    }
}
