mod register;

use std::process::ExitCode;
use std::time::Duration;
use std::{env, io};

use ldm_windows::{console, process};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

const APP: &str = "LibreDownloadManager.exe";
/// An app that cannot start exits within this time.
const APP_START: Duration = Duration::from_millis(400);

const USAGE: &str = "\
Usage: ldm-native-host --register | --unregister

Tells the browsers of this user where to find this program, or makes them forget it.
Without an option it waits for a message from a browser.
";

/// `None` if a browser has started the program. It passes who is asking, never an option of ours.
pub fn run_command() -> Option<ExitCode> {
    let argument = env::args_os().nth(1)?;
    let action = match argument.to_str()? {
        "--register" => register::register,
        "--unregister" => register::unregister,
        "--help" => {
            console::attach_to_parent();
            print!("{USAGE}");
            return Some(ExitCode::SUCCESS);
        }
        _ => return None,
    };
    console::attach_to_parent();
    Some(match env::current_exe().and_then(|program| action(&program)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ldm-native-host: {error}");
            ExitCode::FAILURE
        }
    })
}

pub fn open_app() -> io::Result<()> {
    let program = env::current_exe()?.with_file_name(APP);
    if !program.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is missing", program.display())));
    }
    // The click in the browser gives this process the right to come to the front. It has to
    // hand it on, possibly to an app that is already running and takes over from the new one.
    // SAFETY: has no preconditions.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    match process::spawn_detached(&program, &[], &[])?.wait_timeout(APP_START)? {
        Some(status) if !status.success() => Err(io::Error::other("it stopped right after starting")),
        _ => Ok(()),
    }
}
