//! The connection for commands, and what the server answers.

use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::time::timeout;

use crate::net::BoxedStream;

const PATIENCE: Duration = Duration::from_secs(30);
const MAX_LINE: u64 = 8 * 1024;
const MAX_LINES: usize = 1000;

pub(super) struct Control(BufReader<BoxedStream>);

#[derive(Debug)]
pub(super) struct Reply {
    pub code: u16,
    /// Of all lines, without the code.
    pub lines: Vec<String>,
}

impl Reply {
    pub fn missing(reason: &str) -> Self {
        Self { code: 550, lines: vec![reason.to_owned()] }
    }

    pub fn is_positive(&self) -> bool {
        (200..300).contains(&self.code)
    }

    /// The server does not know the command, or not in this form.
    pub fn is_unknown(&self) -> bool {
        matches!(self.code, 500..=504)
    }

    pub fn text(&self) -> &str {
        self.lines.last().map(String::as_str).unwrap_or_default()
    }

    /// For the user. Never for answers to a name or password, which some servers repeat.
    pub fn describe(&self) -> String {
        let text: String = self.lines.first().map(String::as_str).unwrap_or_default().trim().to_owned();
        let text: String = text.chars().filter(|c| !c.is_control()).take(120).collect();
        format!("the server answered {} {text}", self.code).trim_end().trim_end_matches('.').to_owned()
    }
}

impl Control {
    pub fn new(stream: BoxedStream) -> Self {
        Self(BufReader::new(stream))
    }

    /// For encryption, which begins now. An error if the server has said more than it was asked: that
    /// could come from somebody else.
    pub fn into_stream(self) -> io::Result<BoxedStream> {
        match self.0.buffer().is_empty() {
            true => Ok(self.0.into_inner()),
            false => Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected data")),
        }
    }

    /// `argument` must not contain line breaks.
    pub async fn ask(&mut self, command: &str, argument: &[u8]) -> io::Result<Reply> {
        self.send(command, argument).await?;
        self.reply().await
    }

    pub async fn send(&mut self, command: &str, argument: &[u8]) -> io::Result<()> {
        if argument.iter().any(|byte| matches!(byte, b'\r' | b'\n' | 0)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the address is not valid"));
        }
        let separator: &[u8] = if argument.is_empty() { b"" } else { b" " };
        let line = [command.as_bytes(), separator, argument, b"\r\n"].concat();
        timeout(PATIENCE, async {
            self.0.write_all(&line).await?;
            self.0.flush().await
        })
        .await
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
    }

    pub async fn reply(&mut self) -> io::Result<Reply> {
        self.reply_within(PATIENCE).await
    }

    pub async fn reply_within(&mut self, patience: Duration) -> io::Result<Reply> {
        timeout(patience, self.read_reply()).await.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
    }

    async fn read_reply(&mut self) -> io::Result<Reply> {
        let first = self.line().await?;
        let nonsense = || io::Error::new(io::ErrorKind::InvalidData, "this is not an FTP server");
        let code = first.get(..3).filter(|code| code.bytes().all(|byte| byte.is_ascii_digit()));
        let code = code.ok_or_else(nonsense)?.to_owned();
        let mut lines = vec![first[3..].trim_start_matches(['-', ' ']).to_owned()];
        if first[3..].starts_with('-') {
            loop {
                let line = self.line().await?;
                let is_last = line.starts_with(&code) && !line[3..].starts_with('-');
                lines.push(if line.starts_with(&code) {
                    line[3..].trim_start_matches(['-', ' ']).to_owned()
                } else {
                    line
                });
                if is_last {
                    break;
                }
                if lines.len() > MAX_LINES {
                    return Err(nonsense());
                }
            }
        }
        Ok(Reply { code: code.parse().map_err(|_| nonsense())?, lines })
    }

    async fn line(&mut self) -> io::Result<String> {
        let mut line = Vec::new();
        (&mut self.0).take(MAX_LINE).read_until(b'\n', &mut line).await?;
        if line.pop() != Some(b'\n') {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        Ok(super::text(&line))
    }

    /// Whether the server is still there. Drops what it has said meanwhile, such as a second answer to
    /// the end of the last file.
    pub async fn is_ready(&mut self) -> bool {
        poll_fn(|context| {
            loop {
                match Pin::new(&mut self.0).poll_fill_buf(context) {
                    Poll::Pending => return Poll::Ready(true),
                    Poll::Ready(Ok(said)) if !said.is_empty() && !said.starts_with(b"421") => {
                        let length = said.len();
                        Pin::new(&mut self.0).consume(length);
                    }
                    Poll::Ready(_) => return Poll::Ready(false),
                }
            }
        })
        .await
    }
}
