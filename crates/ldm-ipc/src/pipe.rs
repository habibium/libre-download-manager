//! Client side of a named pipe.

use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use std::{ptr, thread};

use ldm_windows::check;
use ldm_windows::security::is_own;
use ldm_windows::text::wide;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY,
    ERROR_PIPE_NOT_CONNECTED, HANDLE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OVERLAPPED, ReadFile, SECURITY_IDENTIFICATION, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};

const PREFIX: &str = r"\\.\pipe\";
/// How long an engine is given that is between two clients or just shutting down.
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);
const BUSY_WAIT_MILLISECONDS: u32 = 20;

/// Behaves like a `UnixStream`.
pub struct Stream {
    pipe: OwnedHandle,
    /// Set when a read or write has ended. One is enough, since both need `&mut self`.
    done: OwnedHandle,
    read_timeout: AtomicU32,
}

/// Fails with `InvalidInput` if this can never lead to an engine of the current user.
pub fn check_address(address: &Path) -> io::Result<()> {
    let address = address.to_string_lossy();
    if address.is_empty() {
        return Err(unusable("LDM_STATE_DIR is set, so LDM_SOCKET has to name a pipe of its own"));
    }
    // Also keeps requests on this computer: a server name would lead to another one.
    let is_pipe = address.get(..PREFIX.len()).is_some_and(|start| start.eq_ignore_ascii_case(PREFIX))
        && address.len() > PREFIX.len();
    if is_pipe { Ok(()) } else { Err(unusable(r"LDM_SOCKET is not a pipe such as \\.\pipe\name")) }
}

pub fn connect(address: &Path) -> io::Result<Stream> {
    check_address(address)?;
    let deadline = Instant::now() + BUSY_TIMEOUT;
    let pipe = loop {
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            // The other end may learn who we are, but not act on our behalf.
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(address);
        match opened.as_ref().map_err(|error| error.raw_os_error().map(|code| code as u32)) {
            Err(Some(ERROR_PIPE_BUSY)) if Instant::now() < deadline => {
                // SAFETY: the name ends with a zero. Whether it worked shows the next attempt.
                unsafe { WaitNamedPipeW(wide(address).as_ptr(), BUSY_WAIT_MILLISECONDS) };
            }
            // The name is on its way out, or somebody else has it.
            Err(Some(ERROR_ACCESS_DENIED)) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(BUSY_WAIT_MILLISECONDS.into()));
            }
            _ => break OwnedHandle::from(opened?),
        }
    };
    // Anybody can create a pipe with this name, and requests carry cookies.
    if !is_own(&pipe)? {
        return Err(unusable("another user has taken the name of the download engine's pipe"));
    }
    // SAFETY: a handle other than null is valid and ours.
    let done = unsafe {
        let event = CreateEventW(ptr::null(), 1, 0, ptr::null());
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(event)
    };
    Ok(Stream { pipe, done, read_timeout: AtomicU32::new(INFINITE) })
}

fn unusable(message: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, message)
}

impl Stream {
    /// `None` waits forever.
    pub fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        let milliseconds = timeout.map_or(INFINITE, |timeout| {
            timeout.as_millis().try_into().unwrap_or(INFINITE - 1).clamp(1, INFINITE - 1)
        });
        self.read_timeout.store(milliseconds, Ordering::Relaxed);
        Ok(())
    }

    /// Runs one read or write to its end, or cancels it when the time is up.
    fn transfer(
        &mut self,
        milliseconds: u32,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        let pipe = self.pipe.as_raw_handle();
        let mut operation = OVERLAPPED { hEvent: self.done.as_raw_handle(), ..Default::default() };
        let mut timed_out = false;
        if let Err(error) = check(start(pipe, &mut operation)) {
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
            // SAFETY: both handles are valid, and the operation is waited for below.
            unsafe {
                if WaitForSingleObject(self.done.as_raw_handle(), milliseconds) != WAIT_OBJECT_0 {
                    timed_out = true;
                    CancelIoEx(pipe, &operation);
                }
            }
        }
        let mut transferred = 0;
        // SAFETY: waits until the system does not use the operation and its buffer any more.
        match check(unsafe { GetOverlappedResult(pipe, &operation, &mut transferred, 1) }) {
            Err(error) if timed_out && error.raw_os_error() == Some(ERROR_OPERATION_ABORTED as i32) => {
                Err(ErrorKind::TimedOut.into())
            }
            result => result.map(|()| transferred as usize),
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let length = buffer.len().try_into().unwrap_or(u32::MAX);
        let timeout = self.read_timeout.load(Ordering::Relaxed);
        // SAFETY: `transfer` returns only when the system is done with the buffer.
        let result = self.transfer(timeout, |pipe, operation| unsafe {
            ReadFile(pipe, buffer.as_mut_ptr(), length, ptr::null_mut(), operation)
        });
        match result {
            Err(error)
                if [ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED]
                    .iter()
                    .any(|&code| error.raw_os_error() == Some(code as i32)) =>
            {
                Ok(0)
            }
            result => result,
        }
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let length = bytes.len().try_into().unwrap_or(u32::MAX);
        // SAFETY: `transfer` returns only when the system is done with the buffer.
        self.transfer(INFINITE, |pipe, operation| unsafe {
            WriteFile(pipe, bytes.as_ptr(), length, ptr::null_mut(), operation)
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
