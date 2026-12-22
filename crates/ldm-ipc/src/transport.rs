//! The byte stream below the protocol: a Unix socket or, on Windows, a named pipe.

#[cfg(unix)]
mod unix {
    use std::io;
    use std::path::Path;

    pub type Stream = std::os::unix::net::UnixStream;

    pub fn connect(address: &Path) -> io::Result<Stream> {
        Stream::connect(address)
    }
}

#[cfg(windows)]
#[path = "pipe.rs"]
mod windows;

#[cfg(unix)]
pub use unix::*;
#[cfg(windows)]
pub use windows::*;
