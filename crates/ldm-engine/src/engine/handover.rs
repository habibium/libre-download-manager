//! Lets the system fetch what is missing while this process may not run, as on iOS.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::{fs, io};

use bytes::Bytes;
use ldm_types::{DownloadId, DownloadInfo, DownloadState, EngineEvent, ProxyMode, ProxySettings};

use super::{Engine, Inner, run_blocking};
use crate::error::Error;
use crate::segments::fill;
use crate::source::{content_range, status_error, total_length};
use crate::store::Record;
use crate::transport::{Body, BoxFuture, Response, TransportError};
use crate::{Result, disk, http, net};

/// Another origin than that of any page.
const ANYWHERE: &str = "http://redirected.invalid/";
const COPY_BUFFER: usize = 256 * 1024;

/// A running download whose missing parts somebody else is to fetch.
#[derive(Clone)]
pub struct HandOver {
    pub id: DownloadId,
    pub url: String,
    /// For the request of every piece, next to [`Piece::range`].
    pub headers: Vec<(String, String)>,
    pub pieces: Vec<Piece>,
}

/// The bytes `start..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub start: u64,
    pub end: u64,
}

impl Piece {
    /// The value of the `Range` header.
    pub fn range(&self) -> String {
        format!("bytes={}-{}", self.start, self.end - 1)
    }
}

/// The complete answer to the request for one piece.
pub struct FetchedPiece {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// Holds the body. Stays where it is.
    pub file: PathBuf,
}

impl Engine {
    /// Stops the running downloads that somebody else can continue and tells
    /// what they lack. They keep their place among the simultaneous downloads,
    /// also across a restart of the engine, until `end_hand_over`.
    ///
    /// Left out, and still running, are downloads without range support and
    /// those with credentials, which other downloaders may send to the target
    /// of a redirect. The same goes for what they cannot do: FTP, and proxies
    /// that only the engine knows.
    pub async fn hand_over(&self, piece_size: u64) -> Vec<HandOver> {
        let _all = self.inner.changes.write().await;
        let ids: Vec<_> = {
            let mut state = self.inner.lock();
            let proxy = state.settings.proxy.clone();
            let running = state.downloads.values_mut().filter(|entry| entry.live.is_some());
            running
                .filter(|entry| can_hand_over(&entry.record))
                .filter(|entry| self.inner.is_open_to_others(&proxy, &entry.record.url))
                .map(|entry| {
                    entry.record.handed_over = true;
                    entry.record.id
                })
                .collect()
        };
        self.inner.stop(&ids, DownloadState::Downloading).await;

        let mut orders = Vec::new();
        {
            let mut state = self.inner.lock();
            for id in &ids {
                let Ok(entry) = state.entry(*id) else { continue };
                // It may have ended or started over just before it could be stopped.
                if entry.record.state != DownloadState::Downloading || !can_hand_over(&entry.record) {
                    entry.record.handed_over = false;
                    if entry.record.state == DownloadState::Downloading {
                        entry.record.state = DownloadState::Queued;
                    }
                } else {
                    let mut headers = entry.record.headers.clone();
                    // The system takes them along to wherever it is redirected, and nobody can change that.
                    http::trim_referrer(&mut headers, ANYWHERE);
                    let source = self.inner.source(entry.record.url.clone(), headers);
                    let validator = entry.record.remote.as_ref().and_then(|remote| remote.if_range());
                    orders.push(HandOver {
                        id: *id,
                        headers: source.request_headers(None, validator),
                        url: source.url,
                        pieces: missing(&entry.record, piece_size.max(1)),
                    });
                }
                self.inner.send(EngineEvent::Updated(entry.info()));
            }
            self.inner.start_queued(&mut state);
        }
        let _ = self.inner.save_all(&ids).await;
        orders
    }

    /// Checks a fetched piece and adds it to the download. An error leaves the
    /// download as it was.
    pub async fn take_back(&self, id: DownloadId, piece: FetchedPiece) -> Result<DownloadInfo> {
        let _turn = self.inner.turn(id).await?;
        let headers = piece.headers.into_iter().map(|(name, value)| (name.to_ascii_lowercase(), value));
        let response = Response {
            status: piece.status,
            url: String::new(),
            headers: headers.collect(),
            body: Box::new(BodyInFile),
            redirects: Vec::new(),
            address: None,
        };
        let (start, end, part) = {
            let mut state = self.inner.lock();
            let record = &state.entry(id)?.record;
            if !record.handed_over {
                return Err(Error::WrongState("this download was not handed over"));
            }
            let (start, end) = place_of(record, &response)?;
            (start, end, record.part_path().ok_or(Error::WrongState("this download has no data yet"))?)
        };
        run_blocking(&self.inner.runtime, move || copy_into(&piece.file, &part, start, end)).await?;
        let info = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            entry.record.spans = fill(&entry.record.spans, start, end);
            let info = entry.info();
            self.inner.send(EngineEvent::Updated(info.clone()));
            info
        };
        let _ = self.inner.save(id).await;
        Ok(info)
    }

    /// Continues everything that was handed over.
    pub async fn end_hand_over(&self) {
        let _all = self.inner.changes.write().await;
        let mut ids = Vec::new();
        {
            let mut state = self.inner.lock();
            for entry in state.downloads.values_mut().filter(|entry| entry.record.handed_over) {
                entry.record.handed_over = false;
                entry.record.state = DownloadState::Queued;
                self.inner.send(EngineEvent::Updated(entry.info()));
                ids.push(entry.record.id);
            }
            self.inner.start_queued(&mut state);
        }
        let _ = self.inner.save_all(&ids).await;
    }
}

impl Inner {
    /// Whether others get the file from this address in the same way.
    fn is_open_to_others(&self, proxy: &ProxySettings, url: &str) -> bool {
        let is_direct = proxy.mode != ProxyMode::Manual || matches!(net::proxy_for(proxy, url), Ok(None));
        is_direct && url.starts_with("http") && self.logins.for_address(url).is_none()
    }
}

fn can_hand_over(record: &Record) -> bool {
    // Nothing is missing then.
    if record.state == DownloadState::Checking {
        return false;
    }
    let is_divisible = record.remote.as_ref().is_some_and(|remote| remote.ranges && remote.total.is_some());
    is_divisible
        && record.part.is_some()
        && !record.finalizing
        && record.headers.iter().all(|(name, _)| http::is_safe_header(name))
        && !http::has_credentials(&record.url)
}

fn missing(record: &Record, piece_size: u64) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for span in &record.spans {
        let mut start = span.done;
        while start < span.end {
            let end = span.end.min(start.saturating_add(piece_size));
            pieces.push(Piece { start, end });
            start = end;
        }
    }
    pieces
}

/// Where the piece belongs, provided that it is part of the same file.
fn place_of(record: &Record, response: &Response) -> Result<(u64, u64)> {
    if response.status != 206 {
        return Err(Error::Rejected(match response.status {
            200..300 => "the server did not send the requested part".to_owned(),
            _ => status_error(response).0.message,
        }));
    }
    let remote = record.remote.as_ref();
    let is_same_file = remote.is_some_and(|remote| remote.is_same_file(response, total_length(response)));
    match content_range(response) {
        Some((start, end, _)) if is_same_file && Some(end) <= remote.and_then(|remote| remote.total) => {
            Ok((start, end))
        }
        _ => Err(Error::Rejected("the server now offers a different file".to_owned())),
    }
}

fn copy_into(piece: &Path, part: &Path, start: u64, end: u64) -> io::Result<()> {
    let mut piece = File::open(piece)?;
    if piece.metadata()?.len() != end - start {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the part is incomplete"));
    }
    if fs::metadata(part)?.len() < end {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the partial file is damaged"));
    }
    let part = disk::open_part(part)?;
    let mut buffer = vec![0; COPY_BUFFER];
    let mut offset = start;
    while offset < end {
        let read = piece.read(&mut buffer)?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let read = read.min((end - offset) as usize);
        disk::write_at(&part, &buffer[..read], offset)?;
        offset += read as u64;
    }
    disk::sync_data(&part)
}

struct BodyInFile;

impl Body for BodyInFile {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async { Ok(None) })
    }
}
