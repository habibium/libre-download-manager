//! Values below `HKEY_CURRENT_USER`.

use std::io;
use std::ptr;

use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteKeyExW, RegDeleteKeyValueW,
    RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetValueExW,
};

use crate::text::wide;

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by this module.
        unsafe { RegCloseKey(self.0) };
    }
}

fn check(status: u32) -> io::Result<()> {
    if status == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(status as i32)) }
}

/// Creates the key if necessary. An empty `name` stands for its default value.
pub fn write(key: &str, name: &str, value: &str) -> io::Result<()> {
    let mut opened = ptr::null_mut();
    let value = wide(value);
    // SAFETY: all strings end with a zero, and the length includes it.
    unsafe {
        check(RegCreateKeyExW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            ptr::null(),
            &mut opened,
            ptr::null_mut(),
        ))?;
        let opened = Key(opened);
        let length = size_of_val(value.as_slice()) as u32;
        check(RegSetValueExW(opened.0, wide(name).as_ptr(), 0, REG_SZ, value.as_ptr().cast(), length))
    }
}

pub fn read(key: &str, name: &str) -> Option<String> {
    let mut buffer = vec![0_u16; 1024];
    loop {
        let mut length = size_of_val(buffer.as_slice()) as u32;
        // SAFETY: the buffer is as large as stated.
        let result = check(unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(name).as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut length,
            )
        });
        let units = length as usize / 2;
        match result {
            Ok(()) => return Some(String::from_utf16_lossy(&buffer[..units.saturating_sub(1)])),
            Err(_) if units > buffer.len() => buffer.resize(units, 0),
            Err(_) => return None,
        }
    }
}

pub fn read_number(key: &str, name: &str) -> Option<u32> {
    let mut number = 0_u32;
    let mut length = size_of_val(&number) as u32;
    // SAFETY: the number has room for a value of this kind.
    let result = check(unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&raw mut number).cast(),
            &mut length,
        )
    });
    result.ok().map(|()| number)
}

/// Also succeeds if there is none.
pub fn delete_value(key: &str, name: &str) -> io::Result<()> {
    // SAFETY: both names end with a zero.
    match check(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr()) }) {
        Err(error) if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => Ok(()),
        result => result,
    }
}

/// Fails if there are keys below it.
pub fn delete(key: &str) -> io::Result<()> {
    // SAFETY: the name ends with a zero.
    match check(unsafe { RegDeleteKeyExW(HKEY_CURRENT_USER, wide(key).as_ptr(), 0, 0) }) {
        Err(error) if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => Ok(()),
        result => result,
    }
}

/// Neither values nor keys below it. False if it does not exist.
pub fn is_empty(key: &str) -> bool {
    let mut opened = ptr::null_mut();
    // SAFETY: the name ends with a zero, and the numbers that nobody wants may be null.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide(key).as_ptr(), 0, KEY_QUERY_VALUE, &mut opened) != 0 {
            return false;
        }
        let opened = Key(opened);
        let (mut keys, mut values) = (0, 0);
        let status = RegQueryInfoKeyW(
            opened.0,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
            &mut keys,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut values,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
        status == 0 && keys == 0 && values == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_keys() {
        let key = format!(r"Software\ldm-test-{}\inner", std::process::id());
        let outer = key.strip_suffix(r"\inner").unwrap();
        assert_eq!(read(&key, ""), None);
        assert!(!is_empty(&key));
        let long = "ä".repeat(3000);
        write(&key, "", "default").unwrap();
        write(&key, "long", &long).unwrap();
        assert_eq!(read(&key, "").as_deref(), Some("default"));
        assert_eq!(read(&key, "long"), Some(long));
        delete_value(&key, "long").unwrap();
        delete_value(&key, "long").unwrap();
        assert_eq!(read(&key, "long"), None);
        assert!(!is_empty(&key) && !is_empty(outer));
        assert!(delete(outer).is_err());
        delete(&key).unwrap();
        delete(&key).unwrap();
        assert!(is_empty(outer));
        delete(outer).unwrap();
    }
}
