//! Processes that outlive this one.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Duration;
use std::{env, io, ptr};

use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, WAIT_FAILED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
    DETACHED_PROCESS, GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, STARTF_FORCEOFFFEEDBACK, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};

use crate::check;
use crate::text::wide;

/// Named like its counterpart in the standard library, which cannot start a process without
/// passing on every inheritable handle.
pub struct Process {
    handle: OwnedHandle,
    id: u32,
}

impl Process {
    /// A process that is already running, to wait for.
    pub fn open(id: u32) -> io::Result<Self> {
        // SAFETY: a handle other than null is valid and ours.
        unsafe {
            let handle = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { handle: OwnedHandle::from_raw_handle(handle), id })
        }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn kill(&mut self) -> io::Result<()> {
        if self.try_wait()?.is_some() {
            return Ok(());
        }
        // SAFETY: the handle is valid.
        unsafe { check(TerminateProcess(self.handle.as_raw_handle(), 1)) }
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        loop {
            if let Some(status) = self.wait_milliseconds(INFINITE)? {
                return Ok(status);
            }
        }
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.wait_milliseconds(0)
    }

    /// `None` if it is still running after that time.
    pub fn wait_timeout(&mut self, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        self.wait_milliseconds(timeout.as_millis().try_into().unwrap_or(INFINITE - 1))
    }

    fn wait_milliseconds(&self, milliseconds: u32) -> io::Result<Option<ExitStatus>> {
        // SAFETY: the handle is valid.
        unsafe {
            match WaitForSingleObject(self.handle.as_raw_handle(), milliseconds) {
                WAIT_OBJECT_0 => {
                    let mut code = 0;
                    check(GetExitCodeProcess(self.handle.as_raw_handle(), &mut code))?;
                    Ok(Some(ExitStatus::from_raw(code)))
                }
                WAIT_FAILED => Err(io::Error::last_os_error()),
                _ => Ok(None),
            }
        }
    }
}

/// Starts a program that shares nothing with this process and lives on without it.
///
/// It gets no console and no handles. An inherited one would keep the other end of our
/// standard output waiting, be it the browser or `more`, for as long as the program runs.
/// `arguments` must not need quoting.
pub fn spawn_detached(
    program: &Path,
    arguments: &[&str],
    variables: &[(&str, &OsStr)],
) -> io::Result<Process> {
    let flags = CREATE_UNICODE_ENVIRONMENT | CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS;
    // Firefox ends the job of a native host together with everything still in it. Whoever
    // forbids to leave the job gets the program in there.
    match spawn(program, arguments, variables, flags | CREATE_BREAKAWAY_FROM_JOB) {
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => {
            spawn(program, arguments, variables, flags)
        }
        result => result,
    }
}

fn spawn(
    program: &Path,
    arguments: &[&str],
    variables: &[(&str, &OsStr)],
    flags: u32,
) -> io::Result<Process> {
    let mut command_line = OsString::from("\"");
    command_line.push(program);
    command_line.push("\"");
    for argument in arguments {
        debug_assert!(!argument.is_empty() && !argument.contains([' ', '\t', '"']));
        command_line.push(" ");
        command_line.push(argument);
    }
    let program = wide(program);
    let mut command_line = wide(command_line);
    let environment = environment(variables);
    // Neither the folder of the caller nor the program's own may be blocked by a process
    // that stays.
    let directory = wide(system_root());
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        // No busy cursor for a program that never shows anything.
        dwFlags: STARTF_FORCEOFFFEEDBACK,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: all strings end with a zero, and the two handles are ours if it succeeds.
    unsafe {
        check(CreateProcessW(
            program.as_ptr(),
            command_line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            flags,
            environment.as_ptr().cast(),
            directory.as_ptr(),
            &startup,
            &mut process,
        ))?;
        drop(OwnedHandle::from_raw_handle(process.hThread));
        Ok(Process { handle: OwnedHandle::from_raw_handle(process.hProcess), id: process.dwProcessId })
    }
}

pub fn system_root() -> PathBuf {
    env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
}

/// That of this process with `changes` on top, as `NAME=value` strings in a row.
fn environment(changes: &[(&str, &OsStr)]) -> Vec<u16> {
    // Names differ only in case at times, and the system expects them sorted without regard to it.
    let key = |name: &OsStr| name.to_string_lossy().to_uppercase();
    let mut variables: BTreeMap<_, _> =
        env::vars_os().map(|(name, value)| (key(&name), (name, value))).collect();
    for (name, value) in changes {
        variables.insert(key(name.as_ref()), (name.into(), value.into()));
    }
    let mut block = Vec::new();
    for (name, value) in variables.values() {
        block.extend(name.encode_wide().chain([u16::from(b'=')]).chain(value.encode_wide()).chain([0]));
    }
    block.push(0);
    block
}
