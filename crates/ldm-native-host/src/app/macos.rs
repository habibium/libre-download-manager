//! Shows the app in whose bundle this program lives.

use std::process::{Command, Stdio};
use std::{env, io};

const APP_ID: &str = "io.github.habibium.LibreDownloadManager";

/// Goes through the system, which brings a running app to the front instead of starting it twice.
pub fn open(url: Option<&str>) -> io::Result<()> {
    let exe = env::current_exe()?.canonicalize()?;
    let mut command = Command::new("/usr/bin/open");
    match exe.ancestors().find(|path| path.extension().is_some_and(|extension| extension == "app")) {
        Some(bundle) => command.arg("-a").arg(bundle),
        None => command.args(["-b", APP_ID]),
    };
    let status =
        command.args(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other("it could not be found")) }
}
