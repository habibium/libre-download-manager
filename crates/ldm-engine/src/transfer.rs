//! Runs one download from the first request to the final file name.

mod check;

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ldm_types::DownloadState;
use tokio::sync::watch;
use tokio::task::{Id, JoinSet};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until, timeout};

use crate::engine::Handle;
use crate::limiter::Limiter;
use crate::mirrors::{Lead, Scout};
use crate::segments::{Next, Segments, Taker, UNKNOWN_END, without};
use crate::source::{
    Source, accepts_ranges, content_length, content_range, is_refusal, permanent, status_fault, total_length,
    transient, unsatisfied_total,
};
use crate::sources::{Lane, Situation};
use crate::store::{Published, Remote};
use crate::transport::Response;
use crate::worker::{Fault, Session, Shared, blocking, stopped};
use crate::{disk, filename, links};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);
const CHECKPOINT_INTERVAL: Duration = Duration::from_secs(2);
const SPEED_WINDOW: Duration = Duration::from_secs(4);
/// More connections do not pay off when the rest takes only so many seconds.
const NEAR_THE_END: u64 = 2;
/// A speed limit, and not the servers, sets the pace from this part of it on.
const LIMITED: f64 = 0.85;
/// Before a download with progress goes on with its mirrors alone.
const ORIGIN_PATIENCE: Duration = Duration::from_secs(5);
/// For their tests, if there is nobody else to ask.
const MIRROR_PATIENCE: Duration = Duration::from_secs(20);
/// How often one run may start over because the server does not stick to one file.
const MAX_RESTARTS: u32 = 3;
/// The beginning of a file, which tells whether it is a web page.
const SNIFFED: u64 = 2048;

pub(crate) enum Outcome {
    Completed,
    Stopped,
    Failed(String),
    Torrent(Box<Response>),
}

pub(crate) struct Transfer {
    handle: Handle,
    shared: Arc<Shared>,
    /// The origin. Mirrors are in `shared`.
    source: Arc<Source>,
    global_limiter: Arc<Limiter>,
    stop: watch::Receiver<bool>,
    file: Option<Arc<File>>,
    remote: Option<Remote>,
    /// The server announced range support but did not honour it.
    ranges_broken: bool,
    /// Set once parallel connections have seen different versions of the file.
    single: bool,
    /// How often resumable progress was thrown away.
    restarts: u32,
    /// Answers with the whole file, unchanged, where only the rest was wanted.
    ignored_ranges: u32,
    scouts: Scouts,
}

/// The search for mirrors of the current version of the file.
#[derive(Default)]
struct Scouts {
    lead: Option<Lead>,
    tests_known: bool,
    explores: bool,
    /// Turns true as soon as it is known whether somebody has published a checksum.
    has_checksum: Option<watch::Receiver<bool>>,
    tasks: JoinSet<()>,
}

impl Transfer {
    pub fn new(
        handle: Handle,
        shared: Arc<Shared>,
        global_limiter: Arc<Limiter>,
        stop: watch::Receiver<bool>,
    ) -> Self {
        let remote = handle.record(|record| record.remote.clone());
        let source = shared.sources.lock().unwrap().members()[0].source.clone();
        Self {
            handle,
            shared,
            source,
            global_limiter,
            stop,
            file: None,
            remote,
            ranges_broken: false,
            single: false,
            restarts: 0,
            ignored_ranges: 0,
            scouts: Scouts::default(),
        }
    }

    pub async fn run(mut self, initial: Option<Response>) -> Outcome {
        let outcome = self.attempt(initial).await;
        // They use the entry of the download, which may be gone soon.
        self.scouts.tasks.shutdown().await;
        outcome
    }

    async fn attempt(&mut self, mut initial: Option<Response>) -> Outcome {
        let mut failures = 0;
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
                Fault::Torrent(response) => return Outcome::Torrent(response),
                Fault::Local(message) => return Outcome::Failed(message),
                Fault::Mismatch(_) if self.has_foreign_parts() => self.return_to_origin().await,
                Fault::Mismatch(algorithm) => {
                    if let Some(file) = self.scouts.lead.as_ref().and_then(Lead::release_file) {
                        self.handle.github().forget(&file).await;
                    }
                    self.throw_away().await;
                    let message = format!("the file does not match its {} checksum", algorithm.label());
                    return Outcome::Failed(message);
                }
                Fault::Changed | Fault::NoRanges => {
                    let counted = self.restarts + 1;
                    if let Err(Fault::Net { error, .. }) = self.discard_progress() {
                        return Outcome::Failed(error.message);
                    }
                    // Also if it happened before any data had arrived.
                    self.restarts = counted;
                    self.ranges_broken |= matches!(fault, Fault::NoRanges);
                    self.single = self.restarts > 1;
                }
                Fault::Net { error, .. } => {
                    if !error.transient {
                        self.note_refusal();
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

    /// The download has just failed. Another address helps if this one has worked before, or was only made
    /// for a while.
    fn note_refusal(&self) {
        if self.shared.is_refused.load(Ordering::Relaxed) {
            self.handle.record(|record| {
                record.link.needs_new = self.remote.is_some() || links::is_signed(&record.url);
            });
        }
    }

    /// Opens connections until the file is complete or none of them is left.
    async fn session(&mut self, initial: Option<Response>) -> Result<(), Fault> {
        if self.is_already_complete().await? {
            return Ok(());
        }
        self.handle.set_state(DownloadState::Connecting, None);
        self.test_known_mirrors();
        let (first, failed) = match self.open(initial).await {
            Ok(first) => (Some(first), None),
            Err(Fault::Net { error, .. }) if self.can_go_on_without_origin().await => (None, Some(error)),
            Err(fault) => return Err(fault),
        };
        // Without an answer, it has been proven before.
        let ranges_proven = first.as_ref().is_none_or(|(_, response)| response.status == 206);
        self.handle.set_state(DownloadState::Downloading, None);

        let (stop_workers, workers_stop) = watch::channel(false);
        let remote = self.remote.clone().expect("open() leaves a remote behind");
        let session = Arc::new(Session {
            shared: self.shared.clone(),
            global_limiter: self.global_limiter.clone(),
            file: self.file.clone().expect("open() leaves a file behind"),
            ranges_proven: AtomicBool::new(ranges_proven),
            stop: workers_stop,
        });
        let checkpoints =
            remote.ranges.then(|| tokio::spawn(checkpoint_regularly(self.handle.clone(), session.clone())));

        let mut workers = Workers::default();
        {
            let mut sources = self.shared.sources.lock().unwrap();
            sources.begin(&remote, failed, !remote.ranges || self.single);
            if first.is_some() {
                workers.spawn(&session, sources.open_lane(0), first);
            }
        }
        let mut result = self.supervise(&session, &mut workers).await;

        // Workers write to the file until they have ended, so nothing may
        // touch it before all of them are gone.
        let _ = stop_workers.send(true);
        while let Some((lane, ended)) = workers.next().await {
            self.shared.sources.lock().unwrap().close_lane(&lane);
            if let Err(fault @ Fault::Local(_)) = ended {
                result = Err(fault);
            }
        }
        if let Some(checkpoints) = checkpoints {
            let _ = checkpoints.await;
        }
        self.shared.connections.store(0, Ordering::Relaxed);
        // `finish` syncs and saves a complete file by itself.
        if remote.ranges && result.is_err() {
            checkpoint(&self.handle, &session).await?;
        }
        result
    }

    /// Keeps the connections busy that are of use.
    async fn supervise(&mut self, session: &Arc<Session>, workers: &mut Workers) -> Result<(), Fault> {
        let mut progress = interval(PROGRESS_INTERVAL);
        progress.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut speed = SpeedMeter::new(self.shared.received.load(Ordering::Relaxed));
        loop {
            let situation = self.situation(session);
            let (lanes, wake, is_hopeful) = {
                let mut sources = self.shared.sources.lock().unwrap();
                (sources.plan(situation), sources.wakes_at(), sources.is_hopeful())
            };
            for lane in lanes {
                workers.spawn(session, lane, None);
            }
            if workers.is_empty() && !is_hopeful {
                // Whatever the mirrors did, only the origin decides.
                let trouble = self.shared.sources.lock().unwrap().trouble();
                return Err(trouble.unwrap_or_else(|| transient("no server is left")).into());
            }
            if session.ranges_proven.load(Ordering::Relaxed) {
                self.test_known_mirrors();
                self.explore();
            }
            tokio::select! {
                biased;
                () = stopped(&mut self.stop) => return Err(Fault::Stopped),
                Some((lane, ended)) = workers.next() => {
                    self.shared.sources.lock().unwrap().close_lane(&lane);
                    match ended {
                        Ok(()) => {
                            if self.shared.segments.lock().unwrap().is_complete() {
                                return Ok(());
                            }
                        }
                        Err(Fault::NoRanges) if lane.member == 0 => {
                            if !self.shared.segments.lock().unwrap().collapse() {
                                return Err(Fault::NoRanges);
                            }
                            self.ranges_broken = true;
                            self.handle.record(|record| {
                                record.remote.get_or_insert_default().ranges = false;
                            });
                            self.shared.sources.lock().unwrap().collapse();
                        }
                        Err(Fault::Changed | Fault::NoRanges) if lane.member > 0 => {
                            let mut sources = self.shared.sources.lock().unwrap();
                            sources.refuse(lane.member, "It does not send the same file any more");
                        }
                        Err(Fault::Net { error, crowded, progressed }) => {
                            let mut sources = self.shared.sources.lock().unwrap();
                            sources.failed(lane.member, error, crowded, progressed);
                        }
                        Err(fault) => return Err(fault),
                    }
                }
                _ = progress.tick() => {
                    let received = self.shared.received.load(Ordering::Relaxed);
                    self.shared.speed.store(speed.update(received), Ordering::Relaxed);
                    self.shared.sources.lock().unwrap().measure(situation);
                    self.handle.emit();
                }
                () = sleep_until(wake.unwrap_or_else(Instant::now)), if wake.is_some() => {}
                () = self.shared.sources_changed.notified() => {}
            }
        }
    }

    fn situation(&self, session: &Session) -> Situation {
        let speed = self.shared.speed.load(Ordering::Relaxed);
        let missing = self.shared.segments.lock().unwrap().missing();
        let limits = [&self.shared.limiter, &self.shared.share, &*self.global_limiter];
        let limit = limits.into_iter().map(Limiter::rate).filter(|&rate| rate > 0).min();
        Situation {
            now: Instant::now(),
            allowed: self.handle.connections() as usize,
            is_steady: speed > 0
                && (missing < speed.saturating_mul(NEAR_THE_END)
                    || limit.is_some_and(|limit| speed as f64 >= limit as f64 * LIMITED)),
            // The only stream of a file without range support must not end early.
            is_divisible: self.is_resumable(),
            uses_mirrors: !self.single && session.ranges_proven.load(Ordering::Relaxed),
            uses_announced: self.handle.settings().use_mirrors,
        }
    }

    fn scout(&self) -> Option<Scout> {
        let remote = self.remote.clone().filter(|_| self.is_resumable() && !self.single)?;
        let total = remote.total.filter(|&total| total > 0)?;
        let is_alone = self.handle.record(|record| record.distrusts_mirrors);
        (!is_alone).then(|| Scout { handle: self.handle.clone(), shared: self.shared.clone(), remote, total })
    }

    fn test_known_mirrors(&mut self) {
        if !self.scouts.tests_known
            && let Some(scout) = self.scout()
        {
            self.scouts.tests_known = true;
            let count = self.shared.sources.lock().unwrap().members().len() - 1;
            self.scouts.tasks.spawn(scout.test_known(count));
        }
    }

    fn explore(&mut self) {
        if !self.scouts.explores
            && self.handle.settings().use_mirrors
            && let Some(lead) = &self.scouts.lead
            && let Some(scout) = self.scout()
        {
            self.scouts.explores = true;
            let (sender, receiver) = watch::channel(false);
            self.scouts.has_checksum = lead.release_file().map(|_| receiver);
            self.scouts.tasks.spawn(scout.explore(lead.clone(), sender));
        }
    }

    /// The origin does not answer. That is no reason to stop while there are mirrors for the rest.
    async fn can_go_on_without_origin(&self) -> bool {
        let has_progress = self.shared.segments.lock().unwrap().received() > 0;
        if self.file.is_none() || !self.is_resumable() || !has_progress || !self.scouts.tests_known {
            return false;
        }
        let mut stop = self.stop.clone();
        let tested = async {
            while self.shared.sources.lock().unwrap().is_testing() {
                if self.shared.sources.lock().unwrap().ready_mirrors() > 0 {
                    return;
                }
                sleep(PROGRESS_INTERVAL).await;
            }
        };
        tokio::select! {
            () = stopped(&mut stop) => return false,
            _ = timeout(MIRROR_PATIENCE, tested) => {}
        }
        self.shared.sources.lock().unwrap().ready_mirrors() > 0
    }

    /// Ends when mirrors have waited long enough for the origin to answer.
    async fn mirrors_lose_patience(&self) {
        let has_progress = self.shared.segments.lock().unwrap().received() > 0;
        if !self.is_resumable() || !has_progress {
            return std::future::pending().await;
        }
        sleep(ORIGIN_PATIENCE).await;
        while self.shared.sources.lock().unwrap().ready_mirrors() == 0 {
            sleep(PROGRESS_INTERVAL).await;
        }
    }

    fn has_foreign_parts(&self) -> bool {
        !self.shared.segments.lock().unwrap().foreign().is_empty()
    }

    /// The file is damaged, and mirrors have sent parts of it. Those are fetched again.
    async fn return_to_origin(&mut self) {
        self.scouts.tasks.shutdown().await;
        let foreign = self.shared.segments.lock().unwrap().foreign().to_vec();
        self.handle.change_mirrors(&self.shared, |record| {
            let total = record.remote.as_ref().and_then(|remote| remote.total).unwrap_or(0);
            record.spans = without(&foreign, total);
            record.foreign.clear();
            record.distrusts_mirrors = true;
            for stretch in &foreign {
                let mirror = &mut record.mirrors[stretch.source - 1];
                mirror.is_suspect = true;
                mirror.is_refused = true;
                mirror.note = Some("The file did not match its checksum with the parts from here".to_owned());
            }
            *self.shared.segments.lock().unwrap() = Segments::from_spans(&record.spans, &[]);
        });
        let _ = self.handle.save().await;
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
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // Most likely on a drive that is not plugged in right now.
                if needed.is_some() && !path.parent().is_some_and(Path::is_dir) {
                    return Err(io::ErrorKind::NotConnected.into());
                }
                Ok(None)
            }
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
            self.discard_progress()?;
        }
        let mut whole_file = self.ranges_broken;
        let mut use_if_range = true;
        for _ in 0..6 {
            let resumed = match self.shared.segments.lock().unwrap().next(Taker::default()) {
                Next::Segment(index) => Some(index),
                _ => None,
            };
            let request = match resumed {
                Some(index) => {
                    let range = self.shared.segments.lock().unwrap().request(index);
                    let validator = self.remote.as_ref().and_then(Remote::if_range).filter(|_| use_if_range);
                    (Some(range), validator.map(str::to_owned))
                }
                None => ((!whole_file).then_some((0, UNKNOWN_END)), None),
            };
            let answer = match initial.take().filter(|_| resumed.is_none()) {
                Some(response) => Ok(response),
                None => self.request(request.0, request.1.as_deref()).await,
            };
            let answer = answer.and_then(|response| self.refuse_replacement(response));
            let response = match (answer, resumed) {
                (Ok(response), _) => response,
                (Err(fault), Some(index)) => {
                    self.shared.segments.lock().unwrap().release(index);
                    return Err(fault);
                }
                (Err(fault), None) => return Err(fault),
            };
            if resumed.is_none() && self.remote.is_none() && self.handle.is_torrent(&response) {
                return Err(Fault::Torrent(Box::new(response)));
            }
            let same_file =
                self.remote.as_ref().is_some_and(|r| r.is_same_file(&response, total_length(&response)));
            match (response.status, resumed) {
                (206, Some(index)) => {
                    let start = self.shared.segments.lock().unwrap().range(index).0;
                    match content_range(&response) {
                        Some((from, _, _)) if from == start && same_file => {
                            self.ignored_ranges = 0;
                            self.shared.segments.lock().unwrap().confirm(index);
                            self.accept(&response);
                            return Ok((index, response));
                        }
                        _ => self.discard_progress()?,
                    }
                }
                (206, None) => match content_range(&response) {
                    Some((0, _, Some(total))) => {
                        let remote = Remote::new(&response, Some(total), true);
                        self.start_over(remote, suggested_name(&response)).await?;
                        self.accept(&response);
                        return Ok((0, response));
                    }
                    // Without a total nobody can tell whether this is all of it.
                    _ => whole_file = true,
                },
                (200 | 203, Some(index)) if same_file && self.ignored_ranges < 2 => {
                    self.shared.segments.lock().unwrap().release(index);
                    self.ignored_ranges += 1;
                    if self.ignored_ranges == 1 && request.1.is_some() {
                        // Some servers do not understand their own validators.
                        use_if_range = false;
                    } else {
                        self.ignored_ranges = 2;
                        return Err(transient("the server did not continue where it was asked to").into());
                    }
                }
                // The answer to `If-Range` when the file has changed: this is
                // already the new content from its beginning.
                (200 | 203, _) => {
                    let total = content_length(&response);
                    self.ranges_broken |= resumed.is_some() && same_file;
                    let ranges = total.is_some() && accepts_ranges(&response) && !self.ranges_broken;
                    let remote = Remote::new(&response, total, ranges);
                    self.start_over(remote, suggested_name(&response)).await?;
                    self.accept(&response);
                    return Ok((0, response));
                }
                (416, Some(index)) => {
                    let known = self.remote.as_ref().and_then(|remote| remote.total);
                    if known.is_some() && unsatisfied_total(&response) == known {
                        self.shared.segments.lock().unwrap().release(index);
                        return Err(transient("the server did not continue where it was asked to").into());
                    }
                    self.discard_progress()?;
                }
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

    /// Remembers what else there is to know from an answer that is the file.
    fn accept(&mut self, response: &Response) {
        self.scouts.lead = Some(Lead::new(response));
        self.source.remember(response);
        if let Some(address) = response.address {
            self.source.addresses().agrees(address);
        }
        if let Some(published) = Published::from_headers(response) {
            self.handle.record(|record| record.learn(published));
        }
    }

    /// A login page or an error message must never replace what is already
    /// known to be a file. Progress is kept, so a later attempt can continue.
    fn refuse_replacement(&self, response: Response) -> Result<Response, Fault> {
        if !matches!(response.status, 200 | 203 | 206) {
            return Ok(response);
        }
        let expected = self.handle.record(|record| record.expected_size);
        // `open` asks such a server again, for the whole file.
        let unknown_total = response.status == 206 && total_length(&response).is_none();
        if self.remote.as_ref().is_some_and(|remote| remote.is_replaced_by_message(&response)) {
            // Such as a login page, or one that says that the link has expired.
            self.shared.is_refused.store(true, Ordering::Relaxed);
            Err(permanent("the server returned a web page instead of the file").into())
        } else if expected.is_some() && total_length(&response) != expected && !unknown_total {
            Err(permanent("the server now offers a different file").into())
        } else {
            Ok(response)
        }
    }

    async fn request(&self, range: Option<(u64, u64)>, if_range: Option<&str>) -> Result<Response, Fault> {
        let mut stop = self.stop.clone();
        let response = tokio::select! {
            () = stopped(&mut stop) => return Err(Fault::Stopped),
            response = self.source.get(range, if_range) => response,
            () = self.mirrors_lose_patience() => Err(transient("the server does not respond")),
        };
        self.shared.is_refused.store(response.as_ref().is_ok_and(is_refusal), Ordering::Relaxed);
        Ok(response?)
    }

    /// The next request starts from zero. What the server said about the file
    /// so far stays known, to recognise answers that are not the file.
    fn discard_progress(&mut self) -> Result<(), Fault> {
        let had_progress = self.shared.segments.lock().unwrap().received() > 0;
        if had_progress && self.is_resumable() {
            self.restarts += 1;
            if self.restarts > MAX_RESTARTS {
                return Err(permanent("the file keeps changing on the server").into());
            }
        }
        *self.shared.segments.lock().unwrap() = Segments::default();
        self.handle.record(|record| {
            record.spans.clear();
            record.foreign.clear();
            record.verified = false;
        });
        Ok(())
    }

    /// Prepares an empty partial file, named `suggested` unless the user chose a name.
    async fn start_over(&mut self, remote: Remote, suggested: String) -> Result<(), Fault> {
        self.discard_progress()?;
        let end = remote.total.unwrap_or(UNKNOWN_END);
        let length = remote.total.unwrap_or(0);
        match self.file.clone() {
            Some(file) => {
                // The saved state must not claim ranges that are about to vanish.
                self.handle.save().await?;
                blocking(move || {
                    file.set_len(0)?;
                    file.set_len(length)
                })
                .await?;
            }
            None => {
                let file = self.create_part(suggested).await?;
                let file = Arc::new(file);
                self.file = Some(file.clone());
                blocking(move || file.set_len(length)).await?;
            }
        }
        let segments = Segments::whole(end, remote.ranges);
        let spans = segments.spans();
        *self.shared.segments.lock().unwrap() = segments;
        self.scouts.tasks.shutdown().await;
        self.scouts = Scouts::default();
        self.remote = Some(remote.clone());
        self.handle.change_mirrors(&self.shared, |record| {
            record.forget_version();
            record.remote = Some(remote);
            record.spans = spans;
        });
        // Not worth saving before anything has arrived: the next start would ask again.
        Ok(())
    }

    /// Settles the file name. The state knows about the partial file before it
    /// exists, otherwise a crash in between would leave it behind.
    async fn create_part(&self, suggested: String) -> Result<File, Fault> {
        let wanted = self.handle.record(|record| match record.filename_fixed {
            true => record.filename.clone(),
            false => suggested,
        });
        let directory = self.handle.settle_directory(&wanted);
        let mut number = 0;
        loop {
            let (folder, name) = (directory.clone(), wanted.clone());
            number = blocking(move || disk::free_number(&folder, &name, number)).await?;
            let name = filename::numbered(&wanted, number);
            let part = disk::part_name(&name);
            number += 1;
            if !self.handle.claim_part(name, part.clone()) {
                continue;
            }
            let _ = self.handle.save().await;
            let path = directory.join(part);
            let created = blocking(move || match disk::create(&path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(None),
                created => created.map(Some),
            })
            .await;
            match created {
                Ok(Some(file)) => return Ok(file),
                Ok(None) => {}
                Err(fault) => {
                    self.handle.record(|record| record.part = None);
                    return Err(fault);
                }
            }
        }
    }

    async fn finish(&mut self) -> Result<(), Fault> {
        let spans = self.shared.segments.lock().unwrap().spans();
        let total = spans.last().map_or(0, |span| span.end);
        self.handle.record(|record| {
            record.spans = spans;
            record.remote.get_or_insert_default().total = Some(total);
        });
        self.check().await?;
        let file = self.file.clone().expect("a finished download has a file");
        let (part, directory, name) = self.handle.record(|record| {
            (record.part_path().expect("a partial file"), record.directory.clone(), record.filename.clone())
        });
        let (url, referrer) =
            self.handle.record(|record| (record.url.clone(), record.referrer().map(str::to_owned)));
        let path = part.clone();
        let promises_file = links::promises_file(&url, &name);
        let is_page = blocking(move || {
            disk::complete(&file, &path, &url, referrer.as_deref())?;
            Ok(promises_file && starts_like_page(&path))
        });
        let is_page = is_page.await?;
        self.handle.record(|record| record.link.is_page = is_page);
        // Somebody may have changed it until here, but not once `finalizing` is set.
        let wanted = self.handle.record(|record| {
            record.finalizing = true;
            record.filename.clone()
        });
        let mut number = 0;
        let renamed = loop {
            // Saved before renaming, so that `recover` finds the file after a crash.
            let name = filename::numbered(&wanted, number);
            self.handle.record(|record| record.filename = name.clone());
            let _ = self.handle.save().await;
            let (part, target) = (part.clone(), directory.join(name));
            let renamed = blocking(move || match disk::rename_new(&part, &target) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                renamed => renamed.and_then(|()| disk::sync_parent(&target)).map(|()| true),
            });
            match renamed.await {
                Ok(true) => break Ok(()),
                Ok(false) => {}
                Err(fault) => break Err(fault),
            }
            let (folder, name) = (directory.clone(), wanted.clone());
            match blocking(move || disk::free_number(&folder, &name, number + 1)).await {
                Ok(free) => number = free,
                Err(fault) => break Err(fault),
            }
        };
        self.handle.record(|record| {
            record.finalizing = false;
            if renamed.is_ok() {
                record.part = None;
                record.count_shares();
            }
        });
        renamed
    }
}

fn starts_like_page(path: &Path) -> bool {
    let mut start = Vec::new();
    let read = File::open(path).and_then(|file| file.take(SNIFFED).read_to_end(&mut start));
    read.is_ok() && links::looks_like_page(&start)
}

pub(crate) fn suggested_name(response: &Response) -> String {
    let name = filename::from_response(
        response.header("content-disposition"),
        &response.url,
        response.header("content-type"),
    );
    // Some servers compress although they were asked not to. The bytes are kept as they come.
    let extension = match response.header("content-encoding").map(str::trim) {
        Some("gzip" | "x-gzip") if !name.ends_with(".gz") && !name.ends_with(".tgz") => ".gz",
        Some("br") if !name.ends_with(".br") => ".br",
        Some("zstd") if !name.ends_with(".zst") => ".zst",
        _ => "",
    };
    name + extension
}

/// Records on disk what is on disk. The order matters: the state must never
/// claim bytes that a power failure could still take away.
async fn checkpoint(handle: &Handle, session: &Session) -> Result<(), Fault> {
    let (spans, foreign) = {
        let segments = session.shared.segments.lock().unwrap();
        (segments.spans(), segments.foreign().to_vec())
    };
    let file = session.file.clone();
    blocking(move || disk::sync_data(&file)).await?;
    handle.record(|record| (record.spans, record.foreign) = (spans, foreign));
    // If this fails, the older state still holds.
    let _ = handle.save().await;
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

/// The connections of a session.
#[derive(Default)]
struct Workers {
    tasks: JoinSet<Result<(), Fault>>,
    lanes: HashMap<Id, Arc<Lane>>,
}

impl Workers {
    fn spawn(&mut self, session: &Arc<Session>, lane: Arc<Lane>, first: Option<(usize, Response)>) {
        let id = session.spawn_worker(&mut self.tasks, lane.clone(), first);
        self.lanes.insert(id, lane);
    }

    fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// Waits for one of them to end.
    async fn next(&mut self) -> Option<(Arc<Lane>, Result<(), Fault>)> {
        let (id, result) = match self.tasks.join_next_with_id().await? {
            Ok((id, result)) => (id, result),
            Err(error) => (error.id(), Err(Fault::Local("internal error in a connection".to_owned()))),
        };
        Some((self.lanes.remove(&id).expect("every task has a lane"), result))
    }
}

pub(crate) struct SpeedMeter {
    samples: VecDeque<(Instant, u64)>,
}

impl SpeedMeter {
    pub fn new(received: u64) -> Self {
        Self { samples: VecDeque::from([(Instant::now(), received)]) }
    }

    pub fn update(&mut self, received: u64) -> u64 {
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
