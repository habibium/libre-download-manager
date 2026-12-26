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

use std::io::{self, Read};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::{process, thread};

use requests::{Request, Response, TIMEOUT};

fn main() -> ExitCode {
    #[cfg(windows)]
    if let Some(result) = windows::run_command() {
        return result;
    }
    let (sender, receiver) = channel();
    thread::spawn(move || serve(&sender));
    let response = wait(&receiver).unwrap_or_else(|_| Response::timeout());
    match framing::write(&mut io::stdout().lock(), &response) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

enum Step {
    /// The request is there, and this is how long it may take.
    Limit(std::time::Duration),
    Done(Response),
}

fn wait(steps: &Receiver<Step>) -> Result<Response, RecvTimeoutError> {
    let mut limit = TIMEOUT;
    loop {
        match steps.recv_timeout(limit)? {
            Step::Limit(longer) => limit = longer,
            Step::Done(response) => return Ok(response),
        }
    }
}

fn serve(steps: &Sender<Step>) {
    let request = framing::read(&mut io::stdin().lock()).map_err(Response::error);
    let response = match request.and_then(|message| Request::parse(&message)) {
        Ok(request) => {
            let _ = steps.send(Step::Limit(request.timeout()));
            if request.ends_with_browser() {
                thread::spawn(exit_with_browser);
            }
            request.answer()
        }
        Err(response) => response,
    };
    let _ = steps.send(Step::Done(response));
}

/// The engine gives up a search whose client is gone.
fn exit_with_browser() {
    let _ = io::stdin().lock().read(&mut [0]);
    process::exit(1);
}
