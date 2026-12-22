//! Native messaging frames: a 32-bit length in native byte order, then JSON.

use std::fmt;
use std::io::{self, Read, Write};

use serde::Serialize;

/// Requests hold a URL, a few names and cookies; browsers cap those far below this.
pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
/// Browsers drop larger messages and disconnect.
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub enum FrameError {
    TooLarge,
    Incomplete,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("the request is too large"),
            Self::Incomplete => f.write_str("the request is incomplete"),
        }
    }
}

pub fn read(input: &mut impl Read) -> Result<Vec<u8>, FrameError> {
    let mut length = [0; 4];
    input.read_exact(&mut length).map_err(|_| FrameError::Incomplete)?;
    let length = u32::from_ne_bytes(length) as usize;
    if length > MAX_REQUEST_BYTES {
        return Err(FrameError::TooLarge);
    }
    let mut message = vec![0; length];
    input.read_exact(&mut message).map_err(|_| FrameError::Incomplete)?;
    Ok(message)
}

pub fn write(output: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    if body.len() > MAX_RESPONSE_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut frame = (body.len() as u32).to_ne_bytes().to_vec();
    frame.extend(body);
    output.write_all(&frame)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let mut frame = Vec::new();
        write(&mut frame, &serde_json::json!({"name": "日本語"})).unwrap();
        assert_eq!(frame[..4], (frame.len() as u32 - 4).to_ne_bytes());
        assert_eq!(read(&mut frame.as_slice()).unwrap(), "{\"name\":\"日本語\"}".as_bytes());
    }

    #[test]
    fn oversized_requests_are_refused_unread() {
        let frame = u32::MAX.to_ne_bytes();
        assert!(matches!(read(&mut frame.as_slice()), Err(FrameError::TooLarge)));
        let mut largest = (MAX_REQUEST_BYTES as u32).to_ne_bytes().to_vec();
        largest.resize(4 + MAX_REQUEST_BYTES, b' ');
        assert_eq!(read(&mut largest.as_slice()).unwrap().len(), MAX_REQUEST_BYTES);
    }

    #[test]
    fn truncated_requests_are_refused() {
        assert!(matches!(read(&mut [1, 0].as_slice()), Err(FrameError::Incomplete)));
        let mut frame = 9_u32.to_ne_bytes().to_vec();
        frame.extend(b"{}");
        assert!(matches!(read(&mut frame.as_slice()), Err(FrameError::Incomplete)));
    }

    #[test]
    fn oversized_responses_are_not_sent() {
        let mut out = Vec::new();
        assert!(write(&mut out, &"x".repeat(MAX_RESPONSE_BYTES)).is_err());
        assert!(out.is_empty());
    }
}
