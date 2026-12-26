//! Programs that never outlive the engine, nor leave anything running behind.

#[cfg_attr(unix, path = "process/unix.rs")]
#[cfg_attr(windows, path = "process/windows.rs")]
mod platform;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;
use std::{fmt, io};

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::mpsc::{Receiver, Sender, channel};
use tokio::time::timeout;

/// For what is still in the pipes when a program has ended.
const LAST_WORDS: Duration = Duration::from_secs(2);
const BACKLOG: usize = 64;

/// What to start. `Debug` shows the program only: arguments and variables may be private.
#[derive(Clone, Default)]
pub struct Call {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    /// Set, or removed without a value.
    pub environment: Vec<(String, Option<OsString>)>,
    /// To run in, if it matters.
    pub folder: Option<PathBuf>,
    /// Longer lines of its output are dropped.
    pub longest_line: usize,
}

impl fmt::Debug for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Call").field("program", &self.program).finish_non_exhaustive()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Out(String),
    Error(String),
    /// Something was too long to be true.
    Dropped,
}

#[derive(Debug)]
pub enum Event {
    Line(Line),
    /// Without a status if the system does not tell.
    Ended(Option<ExitStatus>),
}

/// Ends with all of its children when this is dropped.
pub struct Running {
    child: Child,
    leash: platform::Leash,
    lines: Receiver<Line>,
    is_silent: bool,
    ended: Option<Option<ExitStatus>>,
}

impl Call {
    /// Needs a Tokio runtime.
    pub fn start(&self) -> io::Result<Running> {
        let mut command = platform::command(&self.program, &self.arguments);
        for (name, value) in &self.environment {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        if let Some(folder) = &self.folder {
            command.current_dir(folder);
        }
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut command = Command::from(command);
        command.kill_on_drop(true);
        let mut child = platform::spawn(&mut command)?;
        let leash = platform::Leash::new(&mut child)?;
        let (sender, lines) = channel(BACKLOG);
        if let Some(output) = child.stdout.take() {
            tokio::spawn(read_lines(output, Line::Out, sender.clone(), self.longest_line));
        }
        if let Some(output) = child.stderr.take() {
            tokio::spawn(read_lines(output, Line::Error, sender, self.longest_line));
        }
        Ok(Running { child, leash, lines, is_silent: false, ended: None })
    }

    /// Everything it writes, or `None` if it does not end in time.
    pub async fn output(&self, patience: Duration) -> io::Result<Option<(Option<ExitStatus>, String)>> {
        let mut running = self.start()?;
        let reading = async {
            let mut text = String::new();
            loop {
                match running.next().await {
                    Event::Line(Line::Out(line) | Line::Error(line)) if text.len() < self.longest_line => {
                        text.push_str(&line);
                        text.push('\n');
                    }
                    Event::Line(_) => {}
                    Event::Ended(status) => return (status, text),
                }
            }
        };
        Ok(timeout(patience, reading).await.ok())
    }
}

impl Running {
    /// Can be cancelled at any time.
    pub async fn next(&mut self) -> Event {
        loop {
            if let Some(status) = self.ended {
                return match timeout(LAST_WORDS, self.lines.recv()).await {
                    Ok(Some(line)) => Event::Line(line),
                    _ => Event::Ended(status),
                };
            }
            tokio::select! {
                biased;
                line = self.lines.recv(), if !self.is_silent => match line {
                    Some(line) => return Event::Line(line),
                    None => self.is_silent = true,
                },
                status = self.child.wait() => {
                    self.ended = Some(status.ok());
                    // A child of it that is left would keep the pipes open.
                    self.leash.let_go();
                }
            }
        }
    }

    /// Asks it to come to an end by itself. False where that is not possible.
    pub fn interrupt(&self) -> bool {
        self.ended.is_none() && self.leash.interrupt()
    }

    pub fn kill(&mut self) {
        if self.ended.is_none() {
            self.leash.kill();
        }
    }

    /// Waits until it is gone, for a while. What it writes does not matter any more.
    pub async fn ends_within(&mut self, patience: Duration) -> bool {
        timeout(patience, async { while !matches!(self.next().await, Event::Ended(_)) {} }).await.is_ok()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.kill();
    }
}

/// ffmpeg renews its line with a carriage return.
async fn read_lines(
    output: impl AsyncRead + Unpin,
    kind: fn(String) -> Line,
    lines: Sender<Line>,
    longest: usize,
) {
    let mut reader = BufReader::with_capacity(16 * 1024, output);
    let mut line = Vec::new();
    let mut is_too_long = false;
    // The other end is gone if this fails.
    while let Ok(available) = reader.fill_buf().await {
        if available.is_empty() {
            break;
        }
        let end = available.iter().position(|byte| matches!(byte, b'\n' | b'\r'));
        let part = &available[..end.unwrap_or(available.len())];
        if line.len() + part.len() > longest {
            is_too_long = true;
            line = Vec::new();
        }
        if !is_too_long {
            line.extend_from_slice(part);
        }
        let used = part.len() + usize::from(end.is_some());
        reader.consume(used);
        if end.is_some() {
            let done =
                if std::mem::take(&mut is_too_long) { Some(Line::Dropped) } else { text(&mut line, kind) };
            if let Some(done) = done
                && lines.send(done).await.is_err()
            {
                return;
            }
        }
    }
    let rest = if is_too_long { Some(Line::Dropped) } else { text(&mut line, kind) };
    if let Some(rest) = rest {
        let _ = lines.send(rest).await;
    }
}

fn text(line: &mut Vec<u8>, kind: fn(String) -> Line) -> Option<Line> {
    let bytes = std::mem::take(line);
    (!bytes.is_empty()).then(|| {
        kind(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn lines_of(text: &[u8], longest: usize) -> Vec<Line> {
        let (sender, mut receiver) = channel(BACKLOG);
        read_lines(text, Line::Out, sender, longest).await;
        let mut lines = Vec::new();
        while let Some(line) = receiver.recv().await {
            lines.push(line);
        }
        lines
    }

    #[tokio::test]
    async fn lines_of_all_kinds() {
        let out = |text: &str| Line::Out(text.to_owned());
        assert_eq!(lines_of(b"a\r\nb\rc\n\nd", 10).await, [out("a"), out("b"), out("c"), out("d")]);
        assert_eq!(lines_of(b"\xff\xfeb\n", 10).await, [out("\u{fffd}\u{fffd}b")]);
        assert_eq!(
            lines_of(b"0123456789x\nok\n0123456789x", 10).await,
            [Line::Dropped, out("ok"), Line::Dropped]
        );
    }

    #[tokio::test]
    async fn endless_lines_need_no_memory() {
        let endless = tokio::io::AsyncReadExt::take(tokio::io::repeat(b'x'), 50_000_000);
        let (sender, mut receiver) = channel(BACKLOG);
        read_lines(endless, Line::Out, sender, 1000).await;
        assert_eq!(receiver.recv().await, Some(Line::Dropped));
        assert_eq!(receiver.recv().await, None);
    }
}
