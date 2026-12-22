use std::{fmt, io};

use ldm_types::DownloadId;

#[derive(Debug)]
pub enum Error {
    NotFound(DownloadId),
    /// Unacceptable input, such as an unsupported URL.
    Invalid(String),
    /// `AddRequest::verify` failed: the server did not hand out the file.
    Rejected(String),
    /// Not possible in the download's current state.
    WrongState(&'static str),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "there is no download {id}"),
            Self::Invalid(message) | Self::Rejected(message) => f.write_str(message),
            Self::WrongState(message) => f.write_str(message),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
