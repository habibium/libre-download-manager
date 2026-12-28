//! What differs between the systems.

/// Pages come from strangers, and the desktop would open anything.
pub fn is_web_page(address: &str) -> bool {
    let lower = address.get(..8).unwrap_or(address).to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;

#[cfg(unix)]
mod unix {
    use std::ffi::OsStr;
    use std::process::{Command, Stdio};
    use std::{env, io, mem, thread};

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

    /// Seconds that the local time was ahead of UTC then.
    pub fn utc_offset(time: u64) -> i64 {
        let Ok(time) = libc::time_t::try_from(time) else { return 0 };
        // SAFETY: both pointers are valid, and nothing changes the environment.
        unsafe {
            let mut local: libc::tm = mem::zeroed();
            if libc::localtime_r(&time, &mut local).is_null() { 0 } else { local.tm_gmtoff }
        }
    }

    /// Hands a file, a folder or a web page to the desktop.
    pub fn open(what: impl AsRef<OsStr>) -> Result<(), String> {
        let what = what.as_ref();
        let is_mac = cfg!(target_os = "macos");
        if !is_mac && env::var_os("DISPLAY").is_none() && env::var_os("WAYLAND_DISPLAY").is_none() {
            return Err(format!("There is no desktop here to open {}", what.display()));
        }
        let program = if is_mac { "open" } else { "xdg-open" };
        let mut child = Command::new(program)
            .arg(what)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("Cannot start {program}: {error}"))?;
        thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsStr;
    use std::process::Command;
    use std::{env, ptr};

    use ldm_windows::console;
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    };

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

    /// Seconds that the local time was ahead of UTC then.
    pub fn utc_offset(time: u64) -> i64 {
        const TICKS: u64 = 10_000_000;
        /// Seconds from 1601 to 1970.
        const EPOCH: u64 = 11_644_473_600;
        let ticks = (time + EPOCH) * TICKS;
        let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        let (mut then, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        let mut result = FILETIME::default();
        // SAFETY: all pointers are valid; without a time zone, the current one is used.
        let converted = unsafe {
            FileTimeToSystemTime(&utc, &mut then) != 0
                && SystemTimeToTzSpecificLocalTime(ptr::null(), &then, &mut local) != 0
                && SystemTimeToFileTime(&local, &mut result) != 0
        };
        let result = u64::from(result.dwHighDateTime) << 32 | u64::from(result.dwLowDateTime);
        if converted { (result as i64 - ticks as i64).div_euclid(TICKS as i64) } else { 0 }
    }

    /// Hands a file, a folder or a web page to the desktop.
    pub fn open(what: impl AsRef<OsStr>) -> Result<(), String> {
        let started = Command::new("explorer.exe").arg(what.as_ref()).spawn();
        started.map(drop).map_err(|error| format!("Cannot start the Explorer: {error}"))
    }
}
