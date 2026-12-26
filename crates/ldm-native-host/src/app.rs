//! Shows the app.

use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, io, thread};

const APP: &str = "ldm-gtk";
/// An app that cannot start, for example without a display, exits within this time.
const APP_START: Duration = Duration::from_millis(400);

/// `url` is for its form for new downloads.
pub fn open(url: Option<&str>) -> io::Result<()> {
    let binary = env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(APP))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(APP));
    let mut app = Command::new(binary)
        .args(url)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Browsers may signal the host's whole process group when they are done with it.
        .process_group(0)
        .spawn()?;
    let deadline = Instant::now() + APP_START;
    while Instant::now() < deadline {
        match app.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(_) => return Err(io::Error::other("it stopped right after starting")),
            None => thread::sleep(Duration::from_millis(20)),
        }
    }
    Ok(())
}
