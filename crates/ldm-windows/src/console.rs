//! The terminal. Text needs no care: the standard library writes Unicode to it, whichever
//! code page is set.

use std::fs::OpenOptions;
use std::os::windows::io::IntoRawHandle;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType};
use windows_sys::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, CONSOLE_SCREEN_BUFFER_INFO, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
    GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    SetConsoleMode, SetStdHandle,
};

fn output() -> HANDLE {
    // SAFETY: has no preconditions.
    unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }
}

/// Lets a program that never opens a console of its own write to that of its caller.
/// Redirected output stays redirected.
pub fn attach_to_parent() {
    // SAFETY: the new handles stay open until the process ends.
    unsafe {
        let missing = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .map(|stream| (stream, GetFileType(GetStdHandle(stream)) == FILE_TYPE_UNKNOWN));
        if !missing.iter().any(|(_, missing)| *missing) || AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        for (stream, _) in missing.into_iter().filter(|(_, missing)| *missing) {
            // `GetConsoleScreenBufferInfo` needs to read.
            if let Ok(console) = OpenOptions::new().read(true).write(true).open("CONOUT$") {
                SetStdHandle(stream, console.into_raw_handle());
            }
        }
    }
}

/// Whether standard output is a console that understands escape sequences from now on.
pub fn enable_escape_sequences() -> bool {
    let mut mode = 0;
    // SAFETY: fails if the output is no console.
    unsafe {
        GetConsoleMode(output(), &mut mode) != 0
            && SetConsoleMode(output(), mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

/// Columns and rows of the visible part.
pub fn size() -> Option<(usize, usize)> {
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: fails if the output is no console.
    if unsafe { GetConsoleScreenBufferInfo(output(), &mut info) } == 0 {
        return None;
    }
    let window = info.srWindow;
    let length = |first: i16, last: i16| usize::try_from(i32::from(last) - i32::from(first) + 1).ok();
    Some((length(window.Left, window.Right)?, length(window.Top, window.Bottom)?))
}
