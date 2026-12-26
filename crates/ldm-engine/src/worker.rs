//! The connections of a running download.

use std::fs::File;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{Notify, watch};
use tokio::task::{Id, JoinSet};
use tokio::time::{Instant, sleep, sleep_until, timeout, timeout_at};

use crate::checksum::Algorithm;
use crate::disk;
use crate::limiter::Limiter;
use crate::segments::{Next, Progress, Segments, Span, Stretch, Taker, UNKNOWN_END};
use crate::source::{content_length, content_range, is_refusal, status_fault, transient};
use crate::sources::{Activity, Lane, Sources};
use crate::transport::{Body, Response, TransportError};

const WRITE_BUFFER: usize = 256 * 1024;
const FLUSH_INTERVAL: Duration = Duration::from_millis(400);
/// A server that answers one request at a time needs this connection closed
/// before it answers the one we are waiting for.
const MAX_HOLD: Duration = Duration::from_secs(3);
const IDLE_WORKER_INTERVAL: Duration = Duration::from_millis(500);

/// Live numbers of a running download.
pub(crate) struct Shared {
    pub segments: Mutex<Segments>,
    pub sources: Mutex<Sources>,
    /// A mirror can be used now.
    pub sources_changed: Notify,
    /// Bytes received during this run. Never decreases.
    pub received: AtomicU64,
    pub connections: AtomicU32,
    pub speed: AtomicU64,
    /// How much of the complete file is compared; `u64::MAX` while nobody needs to know.
    pub checked: AtomicU64,
    pub limiter: Limiter,
    /// Its part of the limit for all downloads.
    pub share: Limiter,
    /// The last answer of the origin was a refusal that another address may cure.
    pub is_refused: AtomicBool,
    segments_changed: Notify,
}

impl Shared {
    pub fn new(spans: &[Span], foreign: &[Stretch], sources: Sources, speed_limit: u64) -> Self {
        Self {
            segments: Mutex::new(Segments::from_spans(spans, foreign)),
            sources: Mutex::new(sources),
            sources_changed: Notify::new(),
            received: AtomicU64::new(0),
            connections: AtomicU32::new(0),
            speed: AtomicU64::new(0),
            checked: AtomicU64::new(u64::MAX),
            limiter: Limiter::new(speed_limit),
            share: Limiter::new(0),
            is_refused: AtomicBool::new(false),
            segments_changed: Notify::new(),
        }
    }
}

pub(crate) enum Fault {
    Stopped,
    /// The server now offers a different file.
    Changed,
    /// A range request was answered with the whole file.
    NoRanges,
    /// The answer is a torrent, which is something else to fetch.
    Torrent(Box<Response>),
    /// Disk trouble; retrying does not help.
    Local(String),
    /// The complete file is not what a checksum promises.
    Mismatch(Algorithm),
    Net {
        error: TransportError,
        /// The server may only dislike the number of connections.
        crowded: bool,
        /// Data had arrived before the connection broke.
        progressed: bool,
    },
}

impl From<TransportError> for Fault {
    fn from(error: TransportError) -> Self {
        Self::Net { error, crowded: false, progressed: false }
    }
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::Local(disk_error(&error))
    }
}

/// For the user.
pub fn disk_error(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull => "the disk is full".to_owned(),
        io::ErrorKind::NotConnected => "the download folder is not available".to_owned(),
        io::ErrorKind::PermissionDenied => "no permission to write to the download folder".to_owned(),
        _ => format!("cannot write the file: {error}"),
    }
}

pub(crate) async fn stopped(stop: &mut watch::Receiver<bool>) {
    // A vanished sender means that the engine is gone.
    let _ = stop.wait_for(|stop| *stop).await;
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, Fault> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => Ok(result?),
        Err(_) => Err(Fault::Local("internal error while writing".to_owned())),
    }
}

fn refused() -> Fault {
    let error = transient("the server refused an additional connection");
    Fault::Net { error, crowded: true, progressed: false }
}

/// What the workers of one session share.
pub(crate) struct Session {
    pub shared: Arc<Shared>,
    pub global_limiter: Arc<Limiter>,
    pub file: Arc<File>,
    /// The origin has honoured a range request, not just announced it.
    pub ranges_proven: AtomicBool,
    pub stop: watch::Receiver<bool>,
}

struct Buffer {
    bytes: Vec<u8>,
    offset: u64,
    flushed: Instant,
}

/// Counts an open connection for as long as it lives.
struct Counted<'a>(&'a AtomicU32);

impl<'a> Counted<'a> {
    fn new(counter: &'a AtomicU32) -> Self {
        counter.fetch_add(1, Ordering::Relaxed);
        Self(counter)
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Session {
    pub fn spawn_worker(
        self: &Arc<Self>,
        workers: &mut JoinSet<Result<(), Fault>>,
        lane: Arc<Lane>,
        first: Option<(usize, Response)>,
    ) -> Id {
        let session = self.clone();
        workers.spawn(async move { session.work(&lane, first).await }).id()
    }

    async fn work(&self, lane: &Lane, mut first: Option<(usize, Response)>) -> Result<(), Fault> {
        let mut stop = self.stop.clone();
        loop {
            let (index, response) = match first.take() {
                Some(first) => first,
                None if lane.is_leaving() => return Ok(()),
                None => {
                    let changed = self.shared.segments_changed.notified();
                    let taker = Taker { source: lane.member, speed: lane.speed() };
                    let next = self.shared.segments.lock().unwrap().next(taker);
                    let index = match next {
                        Next::Segment(index) => index,
                        Next::Finished => return Ok(()),
                        Next::Wait => {
                            lane.set(Activity::Idle);
                            tokio::select! {
                                () = stopped(&mut stop) => return Err(Fault::Stopped),
                                () = changed => {}
                                () = lane.dismissed() => {}
                                () = sleep(IDLE_WORKER_INTERVAL) => {}
                            }
                            continue;
                        }
                    };
                    lane.set(Activity::Asking);
                    let response = tokio::select! {
                        () = stopped(&mut stop) => Err(Fault::Stopped),
                        response = self.request(lane, index) => response,
                        () = lane.dismissed() => {
                            self.release(index);
                            return Ok(());
                        }
                    };
                    match response {
                        Ok(response) => {
                            self.shared.segments.lock().unwrap().confirm(index);
                            self.shared.segments_changed.notify_waiters();
                            (index, response)
                        }
                        Err(fault) => {
                            self.release(index);
                            return Err(fault);
                        }
                    }
                }
            };
            let counted = Counted::new(&self.shared.connections);
            lane.answered(response.address);
            lane.set(Activity::Receiving);
            let start = self.shared.segments.lock().unwrap().range(index).0;
            let mut result = self.receive(lane, index, response).await;
            lane.set(Activity::Asking);
            drop(counted);
            if let Err(Fault::Net { progressed, .. }) = &mut result {
                *progressed = self.shared.segments.lock().unwrap().range(index).0 > start;
            }
            self.release(index);
            result?;
        }
    }

    fn release(&self, index: usize) {
        self.shared.segments.lock().unwrap().release(index);
        self.shared.segments_changed.notify_waiters();
    }

    async fn request(&self, lane: &Lane, index: usize) -> Result<Response, Fault> {
        let (start, end) = self.shared.segments.lock().unwrap().request(index);
        let remote = &lane.remote;
        let response = lane.source.get_part((start, end), remote.if_range()).await;
        if lane.member == 0 {
            self.shared.is_refused.store(response.as_ref().is_ok_and(is_refusal), Ordering::Relaxed);
        }
        let response =
            response.map_err(|error| Fault::Net { crowded: error.transient, error, progressed: false })?;
        // Only the origin may still turn out to be unable to send parts.
        let proven = lane.member > 0 || self.ranges_proven.load(Ordering::Relaxed);
        let changed = || {
            if lane.source.addresses().is_stray(response.address) {
                transient("the servers at this address have different files").into()
            } else {
                Fault::Changed
            }
        };
        match response.status {
            206 => match content_range(&response) {
                Some((from, _, total)) if from == start => {
                    if !remote.is_same_file(&response, total) {
                        return Err(changed());
                    }
                    if let Some(address) = response.address {
                        lane.source.addresses().agrees(address);
                    }
                    if lane.member == 0 {
                        self.ranges_proven.store(true, Ordering::Relaxed);
                    }
                    Ok(response)
                }
                _ if proven => Err(refused()),
                _ => Err(Fault::NoRanges),
            },
            200 | 203 if remote.is_new_version(&response) => Err(changed()),
            200 | 203 if !proven && remote.is_same_file(&response, content_length(&response)) => {
                Err(Fault::NoRanges)
            }
            // Could be anything, such as a page about too many connections. If
            // it matters, the first request of the next session finds out.
            200 | 203 | 416 => Err(refused()),
            _ => Err(status_fault(&response)),
        }
    }

    async fn receive(&self, lane: &Lane, index: usize, response: Response) -> Result<(), Fault> {
        let mut buffer = Buffer { bytes: Vec::new(), offset: 0, flushed: Instant::now() };
        let response_end = content_range(&response).map(|(_, end, _)| end);
        let mut body = response.body;
        let result = self.pump(lane, index, response_end, body.as_mut(), &mut buffer).await;
        self.flush(index, &mut buffer).await?;
        result
    }

    async fn pump(
        &self,
        lane: &Lane,
        index: usize,
        response_end: Option<u64>,
        body: &mut dyn Body,
        buffer: &mut Buffer,
    ) -> Result<(), Fault> {
        let mut stop = self.stop.clone();
        loop {
            let give_up = Instant::now() + lane.source.timing.stall;
            let mut next = body.chunk();
            let chunk = loop {
                tokio::select! {
                    biased;
                    () = stopped(&mut stop) => return Err(Fault::Stopped),
                    chunk = timeout_at(give_up, &mut next) => {
                        break chunk.unwrap_or_else(|_| Err(transient("the server stopped sending")))?;
                    }
                    () = sleep(FLUSH_INTERVAL) => {
                        self.flush(index, buffer).await?;
                        if self.is_cut_off(index).await? {
                            return Ok(());
                        }
                    }
                    () = lane.dismissed() => return Ok(()),
                }
            };
            drop(next);

            let Some(mut chunk) = chunk else {
                let mut segments = self.shared.segments.lock().unwrap();
                let (position, end) = segments.range(index);
                return match end {
                    UNKNOWN_END => {
                        segments.end_reached();
                        Ok(())
                    }
                    _ if position == end || response_end == Some(position) => Ok(()),
                    _ => Err(transient("the connection was closed early").into()),
                };
            };

            let received = chunk.len();
            loop {
                let (offset, accepted) = self.shared.segments.lock().unwrap().claim(index, chunk.len());
                self.shared.received.fetch_add(accepted as u64, Ordering::Relaxed);
                lane.count(accepted);
                self.store(index, buffer, offset, &chunk.split_to(accepted)).await?;
                if !self.is_cut_off(index).await? {
                    if chunk.is_empty() {
                        break;
                    }
                    continue;
                }
                if chunk.is_empty() && response_end == Some(offset + accepted as u64) {
                    // Reading the regular end lets the transport reuse the connection.
                    let _ = timeout(FLUSH_INTERVAL, body.chunk()).await;
                }
                return Ok(());
            }
            if lane.is_leaving() {
                return Ok(());
            }
            tokio::select! {
                () = stopped(&mut stop) => return Err(Fault::Stopped),
                () = self.throttle(index, received) => {}
            }
        }
    }

    /// Whether nothing is left to do for this segment, possibly because it was
    /// split. May have to wait until the other half is in safe hands.
    async fn is_cut_off(&self, index: usize) -> Result<bool, Fault> {
        let mut stop = self.stop.clone();
        let give_up = Instant::now() + MAX_HOLD;
        loop {
            let changed = self.shared.segments_changed.notified();
            let progress = self.shared.segments.lock().unwrap().progress(index);
            match progress {
                Progress::More => return Ok(false),
                Progress::Finished => return Ok(true),
                Progress::Hold => tokio::select! {
                    () = stopped(&mut stop) => return Err(Fault::Stopped),
                    () = changed => {}
                    () = sleep_until(give_up) => {
                        self.shared.segments.lock().unwrap().let_go(index);
                    }
                },
            }
        }
    }

    async fn throttle(&self, index: usize, bytes: usize) {
        self.shared.segments.lock().unwrap().set_throttled(index, true);
        self.shared.limiter.take(bytes).await;
        self.shared.share.take(bytes).await;
        self.global_limiter.take(bytes).await;
        self.shared.segments.lock().unwrap().set_throttled(index, false);
    }

    async fn store(
        &self,
        index: usize,
        buffer: &mut Buffer,
        offset: u64,
        mut data: &[u8],
    ) -> Result<(), Fault> {
        if buffer.bytes.is_empty() {
            buffer.offset = offset;
        }
        while !data.is_empty() {
            let free = WRITE_BUFFER - buffer.bytes.len();
            let (now, later) = data.split_at(free.min(data.len()));
            buffer.bytes.reserve_exact(if buffer.bytes.capacity() == 0 { WRITE_BUFFER } else { 0 });
            buffer.bytes.extend_from_slice(now);
            data = later;
            if buffer.bytes.len() == WRITE_BUFFER {
                self.flush(index, buffer).await?;
            }
        }
        if buffer.flushed.elapsed() >= FLUSH_INTERVAL {
            self.flush(index, buffer).await?;
        }
        Ok(())
    }

    async fn flush(&self, index: usize, buffer: &mut Buffer) -> Result<(), Fault> {
        buffer.flushed = Instant::now();
        if buffer.bytes.is_empty() {
            return Ok(());
        }
        let mut bytes = std::mem::take(&mut buffer.bytes);
        let (file, offset) = (self.file.clone(), buffer.offset);
        let written = bytes.len();
        buffer.bytes = blocking(move || {
            disk::write_at(&file, &bytes, offset)?;
            bytes.clear();
            Ok(bytes)
        })
        .await?;
        buffer.offset += written as u64;
        self.shared.segments.lock().unwrap().wrote(index, written);
        Ok(())
    }
}
