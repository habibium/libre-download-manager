//! The time zone of the user.

use std::ptr;

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
};

const TICKS: u64 = 10_000_000;
/// Seconds from 1601 to 1970.
const EPOCH: u64 = 11_644_473_600;

/// Seconds that the local time is ahead of UTC at that moment, in Unix seconds.
pub fn utc_offset(at: u64) -> i64 {
    let Some(ticks) = at.checked_add(EPOCH).and_then(|seconds| seconds.checked_mul(TICKS)) else { return 0 };
    let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut then, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let mut result = FILETIME::default();
    // SAFETY: all pointers are valid; without a time zone, the current one with its rules for each year
    // is used.
    let converted = unsafe {
        FileTimeToSystemTime(&utc, &mut then) != 0
            && SystemTimeToTzSpecificLocalTimeEx(ptr::null(), &then, &mut local) != 0
            && SystemTimeToFileTime(&local, &mut result) != 0
    };
    let result = u64::from(result.dwHighDateTime) << 32 | u64::from(result.dwLowDateTime);
    if converted { (result as i64 - ticks as i64).div_euclid(TICKS as i64) } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_make_sense() {
        for at in [0, 1_767_571_200, 1_783_209_600] {
            assert!((-12 * 3600..=14 * 3600).contains(&utc_offset(at)));
        }
        assert_eq!(utc_offset(u64::MAX), 0);
    }
}
