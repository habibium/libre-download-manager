//! Runs one download from the first request to the final file name.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use ldm_types::DownloadState;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until};

use crate::engine::Handle;
use crate::limiter::Limiter;
use crate::segments::{Next, Segments, UNKNOWN_END};
use crate::source::{Source, accepts_ranges, content_length, content_range, status_fault, transient};
use crate::store::Remote;
use crate::transport::Response;
use crate::worker::{Fault, Session, Shared, blocking, stopped};
use crate::{disk, filename};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(2);
const SPEED_WINDOW: Duration = Duration::from_secs(4);
/// Fresh starts within one run because the remote file did not stay the same.
const MAX_RESTARTS: u32 = 3;

pub(crate) enum Outcome {
    Completed,
    Stopped,
    Failed(String),
}

pub(crate) struct Transfer {
    handle: Handle,
    shared: Arc<Shared>,
    source: Arc<Source>,
    global_limiter: Arc<Limiter>,
    stop: watch::Receiver<bool>,
    file: Option<Arc<File>>,
    remote: Option<Remote>,
    /// The server announced range support but did not honour it.
    ranges_broken: bool,
    /// Set once parallel connections have seen different versions of the file.
    single: bool,
}

impl Transfer {
    pub fn new(
        handle: Handle,
        shared: Arc<Shared>,
        source: Source,
        global_limiter: Arc<Limiter>,
        stop: watch::Receiver<bool>,
    ) -> Self {
        let remote = handle.record(|record| record.remote.clone());
        Self {
            handle,
            shared,
            source: Arc::new(source),
            global_limiter,
            stop,
            file: None,
            remote,
            ranges_broken: false,
            single: false,
        }
    }

    pub async fn run(mut self, mut initial: Option<Response>) -> Outcome {
        let mut failures = 0;
        let mut restarts = 0;
        loop {
            let before = self.shared.received.load(Ordering::Relaxed);
            let fault = match self.session(initial.take()).await {
                Ok(()) => match self.finish().await {
                    Ok(()) => return Outcome::Completed,
                    Err(fault) => fault,
                },
                Err(fault) => fault,
            };
            self.shared.speed.store(0, Ordering::Relaxed);
            match fault {
                Fault::Stopped => return Outcome::Stopped,
                Fault::Local(message) => return Outcome::Failed(message),
                Fault::Changed | Fault::NoRanges => {
                    restarts += 1;
                    if restarts > MAX_RESTARTS {
                        return Outcome::Failed("the file keeps changing on the server".to_owned());
                    }
                    self.ranges_broken |= matches!(fault, Fault::NoRanges);
                    self.single = restarts > 1;
                    self.forget_progress();
                }
                Fault::Net { error, .. } => {
                    if !error.transient {
                        return Outcome::Failed(error.message);
                    }
                    if self.is_resumable() && self.shared.received.load(Ordering::Relaxed) > before {
                        failures = 0;
                    }
                    failures += 1;
                    if failures > self.handle.settings().max_retries {
                        return Outcome::Failed(error.message);
                    }
                    let delay =
                        self.source.timing.backoff(failures).max(error.retry_after.unwrap_or_default());
                    self.handle.set_state(DownloadState::Retrying, Some(error.message));
                    tokio::select! {
                        () = stopped(&mut self.stop) => return Outcome::Stopped,
                        () = sleep(delay) => {}
                    }
                }
            }
        }
    }

    /// Opens connections until the file is complete or none of them is left.
    async fn session(&mut self, initial: Option<Response>) -> Result<(), Fault> {
        if self.is_already_complete().await? {
            return Ok(());
        }
        self.handle.set_state(DownloadState::Connecting, None);
        let first = self.open(initial).await?;
        self.handle.set_state(DownloadState::Downloading, None);

        let (stop_workers, workers_stop) = watch::channel(false);
        let session = Arc::new(Session {
            source: self.source.clone(),
            shared: self.shared.clone(),
            global_limiter: self.global_limiter.clone(),
            file: self.file.clone().expect("open() leaves a file behind"),
            remote: self.remote.clone().expect("open() leaves a remote behind"),
            workers: AtomicU32::new(0),
            max_workers: AtomicU32::new(u32::MAX),
            stop: workers_stop,
        });
        let checkpoints = session
            .remote
            .ranges
            .then(|| tokio::spawn(checkpoint_regularly(self.handle.clone(), session.clone())));

        let mut workers = JoinSet::new();
        session.spawn_worker(&mut workers, Some(first));
        let mut result = self.supervise(&session, &mut workers).await;

        // Workers write to the file until they have ended, so nothing may
        // touch it before all of them are gone.
        let _ = stop_workers.send(true);
        while let Some(ended) = workers.join_next().await {
            if let Ok(Err(fault @ Fault::Local(_))) = ended {
                result = Err(fault);
            }
        }
        if let Some(checkpoints) = checkpoints {
            let _ = checkpoints.await;
        }
        self.shared.connections.store(0, Ordering::Relaxed);
        if session.remote.ranges {
            checkpoint(&self.handle, &session).await?;
        }
        result
    }

    /// Keeps the wanted number of workers busy.
    async fn supervise(
        &mut self,
        session: &Arc<Session>,
        workers: &mut JoinSet<Result<(), Fault>>,
    ) -> Result<(), Fault> {
        let mut progress = interval(PROGRESS_INTERVAL);
        progress.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut speed = SpeedMeter::new(self.shared.received.load(Ordering::Relaxed));
        // Lowered when the server turns extra connections away.
        let mut server_limit = if session.remote.ranges && !self.single { usize::MAX } else { 1 };
        let mut setbacks = 0;
        let mut hold_off: Option<Instant> = None;

        loop {
            let wanted = (self.handle.connections() as usize).min(server_limit);
            if hold_off.is_none_or(|until| until <= Instant::now()) {
                hold_off = None;
                while workers.len() < wanted {
                    session.spawn_worker(workers, None);
                }
            }
            // The only stream of a file without range support must not end early.
            if self.is_resumable() {
                session.max_workers.store(wanted as u32, Ordering::Relaxed);
            }

            tokio::select! {
                biased;
                () = stopped(&mut self.stop) => return Err(Fault::Stopped),
                Some(ended) = workers.join_next() => {
                    let fault = match ended {
                        Ok(Ok(())) => {
                            if self.shared.segments.lock().unwrap().is_complete() {
                                return Ok(());
                            }
                            continue;
                        }
                        Ok(Err(fault)) => fault,
                        Err(_) => Fault::Local("internal error in a connection".to_owned()),
                    };
                    match fault {
                        Fault::NoRanges => {
                            if !self.shared.segments.lock().unwrap().collapse() {
                                return Err(Fault::NoRanges);
                            }
                            self.ranges_broken = true;
                            server_limit = 1;
                            session.max_workers.store(u32::MAX, Ordering::Relaxed);
                        }
                        Fault::Net { .. } if workers.is_empty() => return Err(fault),
                        Fault::Net { error, crowded } => {
                            if crowded || !error.transient {
                                server_limit = workers.len();
                            }
                            setbacks += 1;
                            hold_off = Some(Instant::now() + self.source.timing.backoff(setbacks));
                        }
                        fault => return Err(fault),
                    }
                }
                _ = progress.tick() => {
                    let received = self.shared.received.load(Ordering::Relaxed);
                    self.shared.speed.store(speed.update(received), Ordering::Relaxed);
                    self.handle.emit();
                }
                () = sleep_until(hold_off.unwrap_or_else(Instant::now)), if hold_off.is_some() => {}
            }
        }
    }

    fn is_resumable(&self) -> bool {
        !self.ranges_broken && self.remote.as_ref().is_some_and(|remote| remote.ranges)
    }

    /// True if only the final renaming was missing.
    async fn is_already_complete(&mut self) -> Result<bool, Fault> {
        if !self.shared.segments.lock().unwrap().is_complete() {
            return Ok(false);
        }
        self.open_existing_part().await
    }

    /// Opens the partial file if it still holds what the saved state claims.
    async fn open_existing_part(&mut self) -> Result<bool, Fault> {
        if self.file.is_some() {
            return Ok(true);
        }
        let (path, needed) = self.handle.record(|record| {
            (record.part_path(), record.spans.iter().filter(|s| s.done > s.start).map(|s| s.done).max())
        });
        let Some(path) = path else { return Ok(false) };
        let file = blocking(move || match disk::open_part(&path) {
            Ok(file) => Ok((file.metadata()?.len() >= needed.unwrap_or(0)).then_some(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        })
        .await?;
        self.file = file.map(Arc::new);
        Ok(self.file.is_some())
    }

    /// Sends the first request and settles whether to continue or start over.
    /// Returns the segment that the response belongs to.
    async fn open(&mut self, mut initial: Option<Response>) -> Result<(usize, Response), Fault> {
        let has_part = self.open_existing_part().await?;
        if !has_part || !self.is_resumable() {
            self.forget_progress();
        }
        let mut whole_file = self.ranges_broken;
        for _ in 0..4 {
            let resumed = match self.shared.segments.lock().unwrap().next() {
                Next::Segment(index) => Some(index),
                _ => None,
            };
            let response = match (initial.take(), resumed) {
                (Some(response), None) => response,
                (_, Some(index)) => {
                    let range = self.shared.segments.lock().unwrap().range(index);
                    let validator = self.remote.as_ref().and_then(Remote::if_range).map(str::to_owned);
                    let response = self.request(Some(range), validator.as_deref()).await;
                    if response.is_err() {
                        self.shared.segments.lock().unwrap().release(index);
                    }
                    response?
                }
                (None, None) => self.request((!whole_file).then_some((0, UNKNOWN_END)), None).await?,
            };
            match (response.status, resumed) {
                (206, Some(index)) => {
                    let start = self.shared.segments.lock().unwrap().range(index).0;
                    let remote = self.remote.as_ref().expect("resuming needs a remote");
                    match content_range(&response) {
                        Some((from, _, total)) if from == start && remote.is_same_file(&response, total) => {
                            return Ok((index, response));
                        }
                        _ => self.forget_progress(),
                    }
                }
                (206, None) => match content_range(&response) {
                    Some((0, _, total)) => {
                        let remote = Remote::new(&response, total, total.is_some());
                        self.start_over(remote, suggested_name(&response)).await?;
                        return Ok((0, response));
                    }
                    _ => whole_file = true,
                },
                // Also the answer to `If-Range` when the file has changed: this
                // is already the new content from its beginning.
                (200 | 203, _) => {
                    let total = content_length(&response);
                    let ranges = total.is_some() && accepts_ranges(&response) && !self.ranges_broken;
                    let remote = Remote::new(&response, total, ranges);
                    self.start_over(remote, suggested_name(&response)).await?;
                    return Ok((0, response));
                }
                (416, Some(_)) => self.forget_progress(),
                (416, None) if !whole_file => whole_file = true,
                (_, resumed) => {
                    if let Some(index) = resumed {
                        self.shared.segments.lock().unwrap().release(index);
                    }
                    return Err(status_fault(&response));
                }
            }
        }
        Err(transient("the server gives contradictory answers").into())
    }

    async fn request(&self, range: Option<(u64, u64)>, if_range: Option<&str>) -> Result<Response, Fault> {
        let mut stop = self.stop.clone();
        tokio::select! {
            () = stopped(&mut stop) => Err(Fault::Stopped),
            response = self.source.get(range, if_range) => Ok(response?),
        }
    }

    fn forget_progress(&mut self) {
        *self.shared.segments.lock().unwrap() = Segments::default();
        self.remote = None;
        self.handle.record(|record| {
            record.remote = None;
            record.spans.clear();
        });
    }

    /// Prepares an empty partial file, named `suggested` unless the user chose a name.
    async fn start_over(&mut self, remote: Remote, suggested: String) -> Result<(), Fault> {
        let end = remote.total.unwrap_or(UNKNOWN_END);
        let length = remote.total.unwrap_or(0);
        match self.file.clone() {
            Some(file) => {
                blocking(move || {
                    file.set_len(0)?;
                    file.set_len(length)
                })
                .await?;
            }
            None => {
                let (directory, wanted) = self.handle.record(|record| {
                    let wanted = if record.filename_fixed { record.filename.clone() } else { suggested };
                    (record.directory.clone(), wanted)
                });
                let (name, part, file) = blocking(move || {
                    let (name, part, file) = disk::create_part(&directory, &wanted)?;
                    file.set_len(length)?;
                    Ok((name, part, file))
                })
                .await?;
                self.file = Some(Arc::new(file));
                self.handle.record(|record| {
                    record.filename = name;
                    record.filename_fixed = true;
                    record.part = Some(part);
                });
            }
        }
        let segments = Segments::whole(end, remote.ranges);
        let spans = segments.spans();
        *self.shared.segments.lock().unwrap() = segments;
        self.remote = Some(remote.clone());
        self.handle.record(|record| {
            record.remote = Some(remote);
            record.spans = spans;
        });
        self.handle.save().await;
        Ok(())
    }

    async fn finish(&mut self) -> Result<(), Fault> {
        let spans = self.shared.segments.lock().unwrap().spans();
        let total = spans.last().map_or(0, |span| span.end);
        self.handle.record(|record| {
            record.spans = spans;
            record.remote.get_or_insert_default().total = Some(total);
        });
        let file = self.file.clone().expect("a finished download has a file");
        blocking(move || file.sync_all()).await?;
        let (part, directory, wanted) = self.handle.record(|record| {
            record.finalizing = true;
            (record.part_path().expect("a partial file"), record.directory.clone(), record.filename.clone())
        });
        self.handle.save().await;
        let published = blocking(move || disk::publish(&part, &directory, &wanted)).await;
        self.handle.record(|record| {
            record.finalizing = false;
            published.map(|name| {
                record.filename = name;
                record.part = None;
            })
        })
    }
}

fn suggested_name(response: &Response) -> String {
    filename::from_response(
        response.header("content-disposition"),
        &response.url,
        response.header("content-type"),
    )
}

/// Records on disk what is on disk. The order matters: the state must never
/// claim bytes that a power failure could still take away.
async fn checkpoint(handle: &Handle, session: &Session) -> Result<(), Fault> {
    let spans = session.shared.segments.lock().unwrap().spans();
    let file = session.file.clone();
    blocking(move || file.sync_data()).await?;
    handle.record(|record| record.spans = spans);
    handle.save().await;
    Ok(())
}

async fn checkpoint_regularly(handle: Handle, session: Arc<Session>) {
    let mut stop = session.stop.clone();
    let mut pause = CHECKPOINT_INTERVAL;
    loop {
        tokio::select! {
            () = stopped(&mut stop) => return,
            () = sleep(pause) => {}
        }
        let start = Instant::now();
        if checkpoint(&handle, &session).await.is_err() {
            // The next write reports the problem.
            return;
        }
        // Do not keep a slow disk busy with syncing.
        pause = CHECKPOINT_INTERVAL.max(start.elapsed() * 5);
    }
}

struct SpeedMeter {
    samples: VecDeque<(Instant, u64)>,
}

impl SpeedMeter {
    fn new(received: u64) -> Self {
        Self { samples: VecDeque::from([(Instant::now(), received)]) }
    }

    fn update(&mut self, received: u64) -> u64 {
        let now = Instant::now();
        self.samples.push_back((now, received));
        while self.samples.len() > 2 && now - self.samples[1].0 >= SPEED_WINDOW {
            self.samples.pop_front();
        }
        let (since, start) = self.samples[0];
        let seconds = (now - since).as_secs_f64();
        if seconds < 0.05 { 0 } else { ((received - start) as f64 / seconds) as u64 }
    }
}
