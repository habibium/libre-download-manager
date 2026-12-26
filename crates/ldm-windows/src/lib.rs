//! What the Windows programs need from the system beyond the standard library.
//!
//! Empty on other systems, so that the workspace has the same members everywhere.
#![cfg(windows)]

pub mod console;
pub mod folders;
pub mod job;
pub mod power;
pub mod process;
pub mod registry;
pub mod security;
pub mod text;
pub mod time;

use std::io;

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

/// Groups the windows and notifications of the programs. The shortcut in the start menu has
/// the same one.
pub const APP_ID: &str = "io.github.habibium.LibreDownloadManager";

/// Turns the result of a function that reports success as a non-zero number into a `Result`.
pub fn check(succeeded: i32) -> io::Result<()> {
    if succeeded == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// For tests: Wine lacks some of what they check, such as files that inherit their access rights.
pub fn is_wine() -> bool {
    // SAFETY: both strings end with a zero, and nothing is called.
    unsafe {
        let system = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        GetProcAddress(system, c"wine_get_version".as_ptr().cast()).is_some()
    }
}
