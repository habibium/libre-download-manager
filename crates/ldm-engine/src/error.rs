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
    /// `IfKnown::Refuse`, with the download that is there.
    Known(DownloadId),
    /// The programs for videos are missing.
    NeedsTools,
    /// Nothing on the page that could be fetched as a video.
    NoMedia(String),
    NeedsLogin(String),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "there is no download {id}"),
            Self::Invalid(message)
            | Self::Rejected(message)
            | Self::NoMedia(message)
            | Self::NeedsLogin(message) => f.write_str(message),
            Self::Known(_) => f.write_str("this download is in the list already"),
            Self::NeedsTools => f.write_str("the programs for videos are missing"),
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
