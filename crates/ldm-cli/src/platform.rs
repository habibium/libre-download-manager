//! What differs between the systems.

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

#[cfg(unix)]
mod unix {
    use std::{env, io};

    use rustix::process::{Pid, test_kill_process};

    pub struct Process(Option<Pid>);

    impl Process {
        pub fn new(id: u32) -> Self {
            Self(i32::try_from(id).ok().and_then(Pid::from_raw))
        }

        pub fn has_ended(&mut self) -> bool {
            self.0.is_none_or(|pid| test_kill_process(pid).is_err())
        }
    }

    /// Whether standard output, which is a terminal, can go back to earlier lines.
    pub fn can_redraw() -> bool {
        env::var_os("TERM").is_some_and(|term| term != "dumb")
    }

    /// Columns and rows.
    pub fn terminal_size() -> Option<(usize, usize)> {
        let size = rustix::termios::tcgetwinsize(io::stdout()).ok()?;
        Some((size.ws_col.into(), size.ws_row.into()))
    }
}

#[cfg(windows)]
mod windows {
    use std::env;

    use ldm_windows::console;

    pub use console::size as terminal_size;

    /// Holds on to the process, so that its number cannot come to mean another one.
    pub struct Process(Option<ldm_windows::process::Process>);

    impl Process {
        pub fn new(id: u32) -> Self {
            Self(ldm_windows::process::Process::open(id).ok())
        }

        pub fn has_ended(&mut self) -> bool {
            self.0.as_mut().is_none_or(|process| !matches!(process.try_wait(), Ok(None)))
        }
    }

    pub fn can_redraw() -> bool {
        env::var_os("TERM").is_none_or(|term| term != "dumb") && console::enable_escape_sequences()
    }
}
