//! The byte stream below the protocol. Windows will get a named pipe here.

use std::io;
use std::path::Path;

#[cfg(unix)]
pub type Stream = std::os::unix::net::UnixStream;

#[cfg(unix)]
pub fn connect(address: &Path) -> io::Result<Stream> {
    Stream::connect(address)
}
