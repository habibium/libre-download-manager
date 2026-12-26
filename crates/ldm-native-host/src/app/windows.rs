//! Shows the app next to this program.

use std::time::Duration;
use std::{env, io};

use ldm_windows::process;
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

const APP: &str = "LibreDownloadManager.exe";
/// An app that cannot start exits within this time.
const APP_START: Duration = Duration::from_millis(400);

pub fn open(url: Option<&str>) -> io::Result<()> {
    let program = env::current_exe()?.with_file_name(APP);
    if !program.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is missing", program.display())));
    }
    // The click in the browser gives this process the right to come to the front. It has to
    // hand it on, possibly to an app that is already running and takes over from the new one.
    // SAFETY: has no preconditions.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    match process::spawn_detached(&program, url.as_slice(), &[])?.wait_timeout(APP_START)? {
        Some(status) if !status.success() => Err(io::Error::other("it stopped right after starting")),
        _ => Ok(()),
    }
}
