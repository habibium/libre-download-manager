use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::{Command as StdCommand, Stdio};

use ldm_windows::job::Job;
use tokio::process::{Child, Command};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn command(program: &Path, arguments: &[OsString]) -> StdCommand {
    let mut command = StdCommand::new(program);
    command.args(arguments).stdin(Stdio::null());
    std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    command
}

pub fn spawn(command: &mut Command) -> io::Result<Child> {
    command.spawn()
}

/// The system ends everything in the job when its last handle is closed, thus also when the engine dies.
pub struct Leash(Option<Job>);

impl Leash {
    pub fn new(child: &mut Child) -> io::Result<Self> {
        let job = Job::new()?;
        if let Some(handle) = child.raw_handle() {
            // SAFETY: the handle belongs to `child` and is open.
            unsafe { job.take_in(handle) }?;
        }
        Ok(Self(Some(job)))
    }

    pub fn let_go(&mut self) {
        self.0 = None;
    }

    pub fn interrupt(&self) -> bool {
        false
    }

    pub fn kill(&mut self) {
        self.0 = None;
    }
}
