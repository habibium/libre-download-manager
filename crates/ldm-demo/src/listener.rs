//! Accepts one client after the other and serves each in a thread of its own.

use std::io::{self, Read, Write};
use std::path::Path;

#[cfg(unix)]
pub fn accept(address: &Path, serve: impl Fn(Box<dyn Client>)) -> io::Result<()> {
    let _ = std::fs::remove_file(address);
    for stream in std::os::unix::net::UnixListener::bind(address)?.incoming() {
        serve(Box::new(stream?));
    }
    Ok(())
}

#[cfg(windows)]
pub fn accept(address: &Path, serve: impl Fn(Box<dyn Client>)) -> io::Result<()> {
    use std::fs::File;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use std::ptr;

    use ldm_windows::security::Access;
    use ldm_windows::text::wide;
    use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES,
    };

    const BUFFER: u32 = 1 << 16;
    let access = Access::current_user_only()?;
    let attributes = access.attributes();
    loop {
        // SAFETY: the name ends with a zero, and the attributes outlive the call. A handle that is
        // valid is ours alone.
        let (pipe, connected) = unsafe {
            let handle = CreateNamedPipeW(
                wide(address).as_ptr(),
                PIPE_ACCESS_DUPLEX,
                PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                &attributes,
            );
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            (OwnedHandle::from_raw_handle(handle), ConnectNamedPipe(handle, ptr::null_mut()) != 0)
        };
        // Clients can be faster than this loop, and may be gone again.
        if connected || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) {
            serve(Box::new(File::from(pipe)));
        }
    }
}

/// Reads and writes in turns, never at the same time.
pub trait Client: Read + Write + Send {}

impl<T: Read + Write + Send> Client for T {}
