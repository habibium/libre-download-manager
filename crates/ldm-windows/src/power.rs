//! Sleeping and shutting down, which every user of a computer may do who sits at it.

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GetLastError};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::Power::SetSuspendState;
use windows_sys::Win32::System::Shutdown::{
    EWX_HYBRID_SHUTDOWN, EWX_POWEROFF, EWX_SHUTDOWN, ExitWindowsEx, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_APPLICATION,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::check;

/// Users have this right, but programs have to switch it on.
fn enable_privilege() -> io::Result<()> {
    let mut token = ptr::null_mut();
    // SAFETY: the handle is ours if it succeeds, and all other pointers are valid during the calls.
    unsafe {
        check(OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token))?;
        let token = OwnedHandle::from_raw_handle(token);
        let mut privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() }],
        };
        check(LookupPrivilegeValueW(ptr::null(), SE_SHUTDOWN_NAME, &mut privileges.Privileges[0].Luid))?;
        check(AdjustTokenPrivileges(
            token.as_raw_handle(),
            0,
            &privileges,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
        ))?;
        // It also succeeds if the user does not have the right.
        match GetLastError() {
            ERROR_SUCCESS => Ok(()),
            error => Err(io::Error::from_raw_os_error(error as i32)),
        }
    }
}

/// Returns when the computer wakes up again.
pub fn sleep() -> io::Result<()> {
    enable_privilege()?;
    // SAFETY: has no preconditions.
    if unsafe { SetSuspendState(false, false, false) } { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Programs with unsaved work may object, as when the user does it.
pub fn shut_down() -> io::Result<()> {
    enable_privilege()?;
    let how = EWX_SHUTDOWN | EWX_POWEROFF | EWX_HYBRID_SHUTDOWN;
    // SAFETY: has no preconditions.
    unsafe { check(ExitWindowsEx(how, SHTDN_REASON_MAJOR_APPLICATION | SHTDN_REASON_FLAG_PLANNED)) }
}
