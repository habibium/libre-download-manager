//! Started by the browser for every single request of the extension. Standard output belongs
//! to the browser and carries nothing but the one answer.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(target_os = "macos", path = "app/macos.rs")]
#[cfg_attr(windows, path = "app/windows.rs")]
mod app;
mod framing;
mod requests;
#[cfg(windows)]
mod windows;

use std::io;
use std::process::ExitCode;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use requests::Response;

/// The extension waits 12 s, and Chromium goes on with its own download after 15 s. Answering
/// before that avoids fetching a file twice.
const TIMEOUT: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    #[cfg(windows)]
    if let Some(result) = windows::run_command() {
        return result;
    }
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let response = match framing::read(&mut io::stdin().lock()) {
            Ok(message) => requests::handle(&message),
            Err(error) => Response::error(error),
        };
        let _ = sender.send(response);
    });
    let response = receiver
        .recv_timeout(TIMEOUT)
        .unwrap_or_else(|_| Response::error("the download engine did not answer in time"));
    match framing::write(&mut io::stdout().lock(), &response) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
