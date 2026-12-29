//! Files of releases, over the engine's own transport.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ldm_engine::files::disk_error;
use ldm_engine::{Request, Response, Route, Transport, TransportError};
use ring::digest::{Context, SHA256};
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};

const PATIENCE: Duration = Duration::from_secs(30);
const ATTEMPTS: u32 = 4;
const BUFFER: usize = 1024 * 1024;
/// No program is larger. A server that sends more is up to something.
const MAX_FILE: u64 = 400 * 1024 * 1024;

fn request(url: &str, from: u64) -> Request {
    let agent = concat!("LibreDownloadManager/", env!("CARGO_PKG_VERSION"));
    let mut headers = vec![
        ("User-Agent".to_owned(), agent.to_owned()),
        ("Accept".to_owned(), "*/*".to_owned()),
        ("Accept-Encoding".to_owned(), "identity".to_owned()),
    ];
    if from > 0 {
        headers.push(("Range".to_owned(), format!("bytes={from}-")));
    }
    Request { url: url.to_owned(), headers, route: Route::default() }
}

/// Every step was encrypted, if the first one was.
fn is_authentic(url: &str, response: &Response) -> bool {
    let mut steps = response.redirects.iter().map(|redirect| &redirect.url).chain([&response.url]);
    !url.starts_with("https:") || steps.all(|step| step.starts_with("https:"))
}

async fn open(transport: &Arc<dyn Transport>, url: &str, from: u64) -> Result<Response, TransportError> {
    let answer = timeout(PATIENCE, transport.get(request(url, from))).await;
    let response = answer.unwrap_or_else(|_| Err(failure("the server does not respond", true)))?;
    if !is_authentic(url, &response) {
        return Err(failure("the server leads to an address without encryption", false));
    }
    match response.status {
        200 | 206 => Ok(response),
        status => Err(failure(format!("the server returned {status}"), status >= 500 || status == 429)),
    }
}

fn failure(message: impl Into<String>, transient: bool) -> TransportError {
    TransportError { message: message.into(), transient, retry_after: None }
}

/// A small file, and every address on the way to it.
pub async fn text(transport: &Arc<dyn Transport>, url: &str) -> Result<(String, Vec<String>), String> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let answer = async {
            let response = open(transport, url, 0).await?;
            let mut steps: Vec<String> = response.redirects.iter().map(|step| step.url.clone()).collect();
            steps.push(response.url.clone());
            let content = timeout(PATIENCE, response.read_all(256 * 1024)).await;
            let content = content.unwrap_or_else(|_| Err(failure("the server does not respond", true)))?;
            Ok::<_, TransportError>((String::from_utf8_lossy(&content).into_owned(), steps))
        };
        match answer.await {
            Ok(answer) => return Ok(answer),
            Err(error) if error.transient && attempt < ATTEMPTS => sleep(pause(attempt)).await,
            Err(error) => return Err(error.message),
        }
    }
}

fn pause(attempt: u32) -> Duration {
    Duration::from_millis(500 << attempt)
}

/// What has arrived so far.
struct Sink {
    file: File,
    hash: Context,
    length: u64,
}

impl Sink {
    fn write(mut self, bytes: &[u8]) -> io::Result<Self> {
        self.file.write_all(bytes)?;
        self.hash.update(bytes);
        self.length += bytes.len() as u64;
        Ok(self)
    }
}

/// Fetches a file, goes on after interruptions, and compares it with the checksum. `progress` gets the
/// bytes so far and, if it is known, how many there will be.
pub async fn file(
    transport: &Arc<dyn Transport>,
    url: &str,
    sha256: &str,
    target: &Path,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<(), String> {
    let created = File::create_new(target).map_err(|error| disk_error(&error))?;
    let mut sink = Some(Sink { file: created, hash: Context::new(&SHA256), length: 0 });
    let mut attempt = 0;
    loop {
        let before = sink.as_ref().map_or(0, |sink| sink.length);
        let error = match receive(transport, url, &mut sink, progress).await {
            Ok(()) => break,
            Err(error) => error,
        };
        let Some(sink) = &sink else { return Err(error.message) };
        attempt = if sink.length > before { 1 } else { attempt + 1 };
        if !error.transient || attempt >= ATTEMPTS {
            return Err(error.message);
        }
        sleep(pause(attempt)).await;
    }
    let Some(sink) = sink else { return Err("internal error".to_owned()) };
    let hash: String = sink.hash.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    if hash != sha256 {
        return Err("the file does not match its checksum".to_owned());
    }
    Ok(())
}

/// The sink is gone if it could not be written to.
async fn receive(
    transport: &Arc<dyn Transport>,
    url: &str,
    sink: &mut Option<Sink>,
    progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<(), TransportError> {
    let start = sink.as_ref().map_or(0, |sink| sink.length);
    let mut response = open(transport, url, start).await?;
    // Some servers send everything again.
    let mut skip = match (start, response.status) {
        (0, _) => 0,
        (_, 206) if starts_at(&response, start) => 0,
        (_, 200) => start,
        _ => return Err(failure("the server did not continue where it was asked to", false)),
    };
    let total = response.header("content-length").and_then(|length| length.parse::<u64>().ok());
    let total = total.map(|length| if skip > 0 { length } else { start + length });
    let mut buffer = Vec::with_capacity(BUFFER);
    loop {
        let chunk = timeout(PATIENCE, response.body.chunk()).await;
        let chunk = chunk.unwrap_or_else(|_| Err(failure("the server stopped sending", true)));
        let is_over = !matches!(chunk, Ok(Some(_)));
        if let Ok(Some(chunk)) = &chunk {
            let skipped = skip.min(chunk.len() as u64);
            skip -= skipped;
            buffer.extend_from_slice(&chunk[skipped as usize..]);
        }
        if !buffer.is_empty() && (is_over || buffer.len() >= BUFFER) {
            let current = sink.take().ok_or_else(|| failure("internal error", false))?;
            let bytes = std::mem::replace(&mut buffer, Vec::with_capacity(BUFFER));
            let written = spawn_blocking(move || current.write(&bytes)).await;
            let written = written.map_err(|_| failure("internal error", false))?;
            let written = written.map_err(|error| failure(disk_error(&error), false))?;
            let length = written.length;
            *sink = Some(written);
            progress(length, total);
            if length > MAX_FILE {
                return Err(failure("the file is too large", false));
            }
        }
        match chunk {
            Ok(Some(_)) => {}
            Ok(None) => {
                let length = sink.as_ref().map_or(0, |sink| sink.length);
                return match total {
                    Some(total) if length < total => Err(failure("the connection was closed early", true)),
                    _ => Ok(()),
                };
            }
            Err(error) => return Err(error),
        }
    }
}

fn starts_at(response: &Response, start: u64) -> bool {
    let range = response.header("content-range").and_then(|range| range.trim().strip_prefix("bytes "));
    range.and_then(|range| range.split('-').next()).is_some_and(|from| from.trim() == start.to_string())
}
