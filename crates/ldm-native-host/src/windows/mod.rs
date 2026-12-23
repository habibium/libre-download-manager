mod register;

use std::env;
use std::process::ExitCode;

use ldm_windows::console;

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
