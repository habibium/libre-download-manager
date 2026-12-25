use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command as StdCommand, Stdio};
use std::sync::Mutex;

use rustix::process::{Pid, Signal, kill_process, kill_process_group};
use tokio::process::{Child, ChildStdin, Command};

#[cfg(target_os = "android")]
const SHELL: &str = "/system/bin/sh";
#[cfg(not(target_os = "android"))]
const SHELL: &str = "/bin/sh";

/// Becomes the program itself. A second process stays next to it that only waits for the end of a pipe,
/// which comes when the engine closes it, or dies in whatever way, and then ends the whole group.
const GUARD: &str =
    r#"exec 3<&0 </dev/null; { read -r line <&3; kill -KILL 0; } >/dev/null 2>&1 & exec 3<&-; exec "$@""#;

/// Otherwise a child could inherit the pipe of another one that is started at the same time, on systems
/// that cannot create one that is not passed on.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub fn command(program: &Path, arguments: &[OsString]) -> StdCommand {
    let mut command = StdCommand::new(SHELL);
    command.args(["-c", GUARD, "ldm-guard"]).arg(program).args(arguments);
    command.stdin(Stdio::piped()).process_group(0);
    // SAFETY: `signal` may be called between fork and exec.
    unsafe {
        command.pre_exec(|| {
            // Ignored in the background of some shells, and that would be passed on.
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        })
    };
    command
}

pub fn spawn(command: &mut Command) -> io::Result<Child> {
    let _turn = ONE_AT_A_TIME.lock().unwrap();
    command.spawn()
}

pub struct Leash {
    pid: Option<Pid>,
    pipe: Option<ChildStdin>,
}

impl Leash {
    pub fn new(child: &mut Child) -> io::Result<Self> {
        let pid = child.id().and_then(|id| Pid::from_raw(id as i32));
        Ok(Self { pid, pipe: child.stdin.take() })
    }

    /// The process has ended and its number may soon be somebody else's.
    pub fn let_go(&mut self) {
        (self.pid, self.pipe) = (None, None);
    }

    /// Only the program, which tells its children itself. Twice would be too much for yt-dlp.
    pub fn interrupt(&self) -> bool {
        self.pid.is_some_and(|pid| kill_process(pid, Signal::INT).is_ok())
    }

    pub fn kill(&mut self) {
        if let Some(pid) = self.pid.take() {
            let _ = kill_process_group(pid, Signal::KILL);
        }
        self.pipe = None;
    }
}
