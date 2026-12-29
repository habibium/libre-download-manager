mod checks;
mod handover;
mod insight;
mod links;
mod media;
mod planning;
mod relocate;
mod renew;
mod torrents;
mod trackers;
mod trial;
mod unpacking;

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io};

use ldm_types::format::{TextInput, display_text};
use ldm_types::{
    AddRequest, DownloadId, DownloadInfo, DownloadState, EngineEvent, IfKnown, Kind, Priority, Settings,
    SettingsPatch, Snapshot, SourceRole,
};
use tokio::runtime;
use tokio::sync::{Notify, OwnedMutexGuard, OwnedRwLockReadGuard, Semaphore, broadcast, watch};
use tokio::task::{JoinError, JoinSet};
use tokio::time::{Instant, sleep, timeout};

use crate::checksum::Checksum;
use crate::clock::{Clock, SystemClock};
use crate::error::Error;
use crate::history::History;
use crate::http::{HttpTransport, has_credentials};
use crate::limiter::Limiter;
use crate::logins::Logins;
use crate::media::MediaClient;
use crate::mirrors::{Fetcher, GitHub, Mirror};
use crate::segments::UNKNOWN_END;
use crate::source::{Source, announced_length};
use crate::sources::Sources;
use crate::statistics::Statistics;
use crate::store::{Leftover, Record, Remote, Store};
use crate::torrent::TorrentClient;
use crate::transfer::{Outcome, Transfer, suggested_name};
use crate::transport::{Response, Transport};
use crate::worker::Shared;
use crate::{Result, filename, links as addresses, net};

pub use handover::{FetchedPiece, HandOver, Piece};
pub(crate) use media::{MediaRecord, likely_name};
pub(crate) use planning::Plan;
pub use planning::PlanTiming;
pub use torrents::TorrentPatience;
pub(crate) use torrents::TorrentRecord;
pub(crate) use trackers::TrackerLists;

const EVENT_BACKLOG: usize = 256;
const MAX_MIRRORS: usize = 32;
/// Of a download while one with a higher priority is running.
const OUTRANKED_CONNECTIONS: u32 = 2;
const SAVE_LANES: usize = 16;
/// Shown while a file is copied to another drive.
const MOVING: &str = "Moving to another drive";
/// For the rest, which is over in a moment.
const MOVING_NEXT: &str = "Moving to its folder";

/// Set by the engine itself, because a wrong value would break the transfer.
const RESERVED_HEADERS: [&str; 12] = [
    "accept-encoding",
    "connection",
    "content-length",
    "host",
    "if-match",
    "if-modified-since",
    "if-none-match",
    "if-range",
    "if-unmodified-since",
    "range",
    "transfer-encoding",
    "upgrade",
];

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Settings and one state file per download. Made private to the user,
    /// because the state of unfinished downloads includes their cookies.
    pub state_dir: PathBuf,
    /// Used until the user picks another folder in the settings.
    pub default_download_dir: PathBuf,
    /// For systems that move an app's folder, as iOS does with every update:
    /// download folders in here are found again at the new place.
    pub home: Option<PathBuf>,
    /// Opens as after [`Engine::hold`].
    pub held: bool,
    pub timing: Timing,
    /// Without one, magnet links are refused and `.torrent` files are files like any other.
    pub torrents: Option<Arc<dyn TorrentClient>>,
    pub torrent_patience: TorrentPatience,
    /// Without one, there are no videos from web pages.
    pub media: Option<Arc<dyn MediaClient>>,
    /// How long [`Engine::await_link`] waits for a click in the browser.
    pub link_patience: Duration,
    /// For the hours of the week and planned downloads.
    pub clock: Arc<dyn Clock>,
    pub plan_timing: PlanTiming,
}

impl EngineConfig {
    pub fn new(state_dir: impl Into<PathBuf>, default_download_dir: impl Into<PathBuf>) -> Self {
        Self {
            state_dir: state_dir.into(),
            default_download_dir: default_download_dir.into(),
            home: None,
            held: false,
            timing: Timing::default(),
            torrents: None,
            torrent_patience: TorrentPatience::default(),
            media: None,
            link_patience: Duration::from_secs(600),
            clock: Arc::new(SystemClock),
            plan_timing: PlanTiming::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Timing {
    /// From sending a request to the response headers, including redirects.
    pub response: Duration,
    /// Silence after which a connection is given up.
    pub stall: Duration,
    /// Doubles with every attempt in a row, up to `backoff_max`.
    pub backoff_base: Duration,
    pub backoff_max: Duration,
    /// How long a command waits until a transfer that it stops has saved everything. A drive that hangs
    /// must not keep somebody from using the others.
    pub ending: Duration,
    /// After this time, a download is not suspected any more of taking the engine down with it.
    pub trial: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            response: Duration::from_secs(60),
            stall: Duration::from_secs(30),
            backoff_base: Duration::from_secs(1),
            backoff_max: Duration::from_secs(60),
            ending: Duration::from_secs(30),
            trial: Duration::from_secs(30),
        }
    }
}

impl Timing {
    pub(crate) fn backoff(&self, attempt: u32) -> Duration {
        let factor = 1u32 << attempt.saturating_sub(1).min(16);
        self.backoff_base.saturating_mul(factor).min(self.backoff_max)
    }
}

/// Cheap to clone; all clones drive the same engine. Transfers stop when the
/// last clone is dropped, but only [`Engine::shutdown`] waits for that.
#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
    _stop_on_drop: Arc<StopOnDrop>,
}

struct StopOnDrop(Arc<Inner>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.begin_shutdown();
    }
}

struct Inner {
    state: Mutex<State>,
    /// Read to save something, written only to close it.
    store: RwLock<Store>,
    /// Saving waits for the disk. Different downloads need not wait for each other.
    save_lanes: [Mutex<()>; SAVE_LANES],
    transport: Arc<dyn Transport>,
    github: Arc<GitHub>,
    timing: Timing,
    link_patience: Duration,
    limiter: Arc<Limiter>,
    logins: Arc<Logins>,
    events: broadcast::Sender<EngineEvent>,
    /// Callers may poll our futures outside of Tokio, for example from Swift or Kotlin.
    runtime: runtime::Handle,
    torrents: torrents::Torrents,
    media: Option<Arc<dyn MediaClient>>,
    state_dir: PathBuf,
    /// Taken for reading to change single downloads, and for writing to stop or hand over all of them.
    changes: Arc<tokio::sync::RwLock<()>>,
    /// Taken for reading from the end of a transfer until its result is saved, which a shutdown waits for.
    ending: Arc<tokio::sync::RwLock<()>>,
    /// Two requests for the same torrent must not both find that it is new.
    adding: tokio::sync::Mutex<()>,
    /// Wakes up whoever watches the clock.
    planner: Arc<Notify>,
    /// One archive at a time.
    unpacking: Semaphore,
}

/// The right to change a download, which only one has at a time, so that nobody restarts what is being
/// deleted. The others stay usable, even if this one waits for its drive.
struct Turn {
    _own: OwnedMutexGuard<()>,
    all: Option<OwnedRwLockReadGuard<()>>,
}

impl Turn {
    /// For what takes long and does not concern transfers. Whoever wants to stop all of them would have to
    /// wait for it, and everybody else for them.
    fn let_others_pass(&mut self) {
        self.all = None;
    }
}

struct State {
    downloads: BTreeMap<DownloadId, Entry>,
    settings: Settings,
    next_id: DownloadId,
    next_queue_position: u64,
    held: bool,
    shutting_down: bool,
    statistics: Statistics,
    history: History,
    upload_history: History,
    is_measuring: bool,
    measured: Option<Instant>,
    /// By downloads that have ended since the last measurement.
    received_since: u64,
    sent_since: u64,
    previews: Vec<torrents::Preview>,
    plans: planning::Plans,
    /// [`Timing::trial`]
    trial: Duration,
}

struct Entry {
    record: Record,
    turn: Arc<tokio::sync::Mutex<()>>,
    history: History,
    upload_history: History,
    live: Option<Live>,
    /// Left over from `AddRequest::verify`.
    initial: Option<Response>,
    /// Of torrents: users that were found before the start, and what `details` has read before.
    peers: Vec<std::net::SocketAddr>,
    facts: Option<Arc<crate::torrent::TorrentFacts>>,
    insight: Option<crate::torrent::TorrentInsight>,
    /// Pauses in a row in which nobody sent anything of this torrent.
    dry_spells: u32,
    /// It gave its place to others for that reason, and waits behind all of them.
    has_yielded: bool,
    /// See [`Engine::await_link`].
    awaits_until: Option<Instant>,
    /// Its file is being copied to another drive.
    copied: Option<Arc<relocate::Copied>>,
    /// Complete, but not yet in the folder that somebody has chosen while it was running.
    moves_next: bool,
    outlook: Arc<planning::Outlook>,
    /// Why it waits, as clients know it.
    note: Option<String>,
    unpacking: Option<Arc<unpacking::Unpacking>>,
}

struct Live {
    shared: Arc<Shared>,
    stop: watch::Sender<bool>,
    /// The state to end up in once stopped.
    then: DownloadState,
    /// Closes when the transfer has ended and its result is saved.
    ended: watch::Receiver<()>,
    measured: Instant,
    measured_bytes: u64,
    active_time: Duration,
    active_before: u64,
    /// What the state knew of the file at the start, in bytes.
    saved_before: u64,
    torrent: Option<Arc<torrents::LiveTorrent>>,
    media: Option<Arc<media::LiveMedia>>,
}

impl Live {
    fn new(
        shared: Arc<Shared>,
        stop: watch::Sender<bool>,
        ended: watch::Receiver<()>,
        active_before: u64,
    ) -> Self {
        Self {
            shared,
            stop,
            then: DownloadState::Paused,
            ended,
            measured: Instant::now(),
            measured_bytes: 0,
            active_time: Duration::ZERO,
            active_before,
            saved_before: 0,
            torrent: None,
            media: None,
        }
    }
}

impl Entry {
    /// Takes back a pause that has not come to an end yet.
    fn goes_on_after_all(&mut self) -> bool {
        let pausing =
            self.live.as_mut().filter(|live| live.is_ending() && live.then == DownloadState::Paused);
        pausing.map(|live| live.then = DownloadState::Queued).is_some()
    }
}

impl Live {
    /// It has been told to stop, and `then` is settled.
    fn is_ending(&self) -> bool {
        *self.stop.borrow()
    }
}

impl Engine {
    /// Loads the saved state and continues every download that was queued or
    /// running when the previous engine stopped. Needs a Tokio runtime.
    pub async fn open(config: EngineConfig) -> Result<Self> {
        Self::open_with_transport(config, Arc::new(HttpTransport::new())).await
    }

    pub async fn open_with_transport(config: EngineConfig, transport: Arc<dyn Transport>) -> Result<Self> {
        let (state_dir, home) = (config.state_dir.clone(), config.home.clone());
        let (media, media_state) = (config.media.clone(), config.state_dir.clone());
        let torrents = torrents::Torrents {
            client: config.torrents,
            settings: watch::Sender::default(),
            upload_limiter: Arc::new(Limiter::new(0)),
            patience: config.torrent_patience,
            cache: config.state_dir.clone(),
            lists: trackers::Lists::default(),
        };
        let (store, settings, mut records, statistics, logins) =
            run_blocking(&runtime::Handle::current(), move || {
                let store = Store::open(&state_dir, home)?;
                if let Some(media) = media {
                    media.clean(&media_state);
                }
                let settings = store.load_settings();
                let mut records = store.load_downloads()?;
                for record in &mut records {
                    if recover(record) {
                        let _ = store.save_download(record.clone());
                    }
                }
                let statistics = store.load_statistics();
                let logins = store.load_logins();
                Ok((store, settings, records, statistics, logins))
            })
            .await?;

        let mut settings = settings.unwrap_or_default();
        if settings.download_dir.as_os_str().is_empty() {
            settings.download_dir = config.default_download_dir;
        }
        clamp(&mut settings);
        checks::repair(&mut settings);
        torrents.follow(&settings);
        transport.set_proxy(&settings.proxy);
        let plans = planning::Plans::new(config.clock, config.plan_timing);
        let outlook = &plans.outlook;
        records.sort_by_key(|record| record.queue_position);
        let next_id = records.iter().map(|record| record.id).max().unwrap_or(0) + 1;
        let next_queue_position = records.iter().map(|record| record.queue_position).max().unwrap_or(0) + 1;

        let inner = Arc::new(Inner {
            limiter: Arc::new(Limiter::new(settings.speed_limit)),
            state: Mutex::new(State {
                downloads: records
                    .into_iter()
                    .map(|record| (record.id, Entry::new(record, None, outlook)))
                    .collect(),
                settings,
                next_id,
                next_queue_position,
                held: config.held,
                shutting_down: false,
                statistics,
                history: History::default(),
                upload_history: History::default(),
                is_measuring: false,
                measured: None,
                received_since: 0,
                sent_since: 0,
                previews: Vec::new(),
                plans,
                trial: config.timing.trial,
            }),
            store: RwLock::new(store),
            save_lanes: Default::default(),
            transport,
            github: Arc::default(),
            timing: config.timing,
            link_patience: config.link_patience,
            logins: Arc::new(Logins::new(logins)),
            events: broadcast::Sender::new(EVENT_BACKLOG),
            runtime: runtime::Handle::current(),
            torrents,
            media: config.media,
            state_dir: config.state_dir,
            changes: Arc::default(),
            ending: Arc::default(),
            adding: tokio::sync::Mutex::default(),
            planner: Arc::default(),
            unpacking: Semaphore::new(1),
        });
        {
            let mut state = inner.lock();
            inner.continue_unpacking(&mut state);
            inner.continue_moves(&mut state);
            inner.start_queued(&mut state);
        }
        inner.watch_the_clock();
        Ok(Self { _stop_on_drop: Arc::new(StopOnDrop(inner.clone())), inner })
    }

    pub async fn add(&self, request: AddRequest) -> Result<DownloadInfo> {
        self.add_or_find(request).await.map(|(info, _)| info)
    }

    /// Also tells whether the download is new. A torrent that is in the list already is not, nor is one that
    /// has waited for this link.
    pub async fn add_or_find(&self, request: AddRequest) -> Result<(DownloadInfo, bool)> {
        if request.media.is_none()
            && let Some(added) = self.add_if_torrent(&request).await
        {
            return added;
        }
        let headers = request_headers(&request)?;
        let url = addresses::parse(&request.url)?;
        if request.if_known == IfKnown::Refuse {
            let known = self.inner.lock().find_known(&url, request.media.is_some(), !request.verify);
            known.map_or(Ok(()), |id| Err(Error::Known(id)))?;
        }
        if let Some(media) = &request.media {
            return self.add_media(&request, &url, media).await.map(|info| (info, true));
        }
        let checksum = request.checksum.as_deref().map(str::trim).filter(|text| !text.is_empty());
        let checksum = checksum.map(Checksum::parse).transpose().map_err(Error::Invalid)?;
        let mirrors = checked_mirrors(&request.mirrors, &url)?;
        if request.directory.as_deref().is_some_and(|directory| !directory.is_absolute()) {
            return Err(Error::Invalid("the download folder must be an absolute path".into()));
        }
        let initial = if request.verify { Some(self.verify(&request, &url, &headers).await?) } else { None };
        let initial = match initial {
            Some((response, _)) if self.inner.is_torrent(&response) => {
                return self.add_fetched_torrent(&request, response).await;
            }
            Some((response, length)) => {
                match self.renew_awaiting(&request, &url, &headers, response, length).await? {
                    renew::Match::Renewed(id) => return self.get(id).map(|info| (info, false)),
                    renew::Match::New(response) => Some((response, length)),
                }
            }
            None => None,
        };

        let mut events = self.inner.events.subscribe();
        let verified = initial.is_some();
        let id = {
            let mut state = self.inner.lock();
            if state.shutting_down {
                return Err(Error::WrongState("the engine is shutting down"));
            }
            let id = state.next_id;
            state.next_id += 1;
            let remote = initial.as_ref().map(|(response, length)| Remote::new(response, *length, false));
            let queue_position = state.take_queue_position();
            let suggestion = request.filename.as_deref().and_then(filename::sanitize);
            let filename = match (&suggestion, &initial) {
                (None, Some((response, _))) => suggested_name(response),
                _ => filename::provisional(suggestion.as_deref(), &url),
            };
            let (plan, directory) = state.plan(&request, &filename, false)?;
            let mut record = Record {
                filename_fixed: suggestion.is_some(),
                filename,
                url,
                headers,
                directory,
                expected_size: initial.as_ref().and_then(|(_, length)| *length),
                remote,
                connections: request.connections.map(|count| count.clamp(1, Settings::MAX_CONNECTIONS)),
                speed_limit: request.speed_limit,
                state: if request.start_paused { DownloadState::Paused } else { DownloadState::Queued },
                priority: request.priority,
                checksum,
                mirrors,
                plan,
                ..Record::new(id, queue_position)
            };
            record.link.page = referring_page(&request).and_then(addresses::page_address);
            let outlook = state.plans.outlook.clone();
            let entry = Entry::new(record, initial.map(|(response, _)| response), &outlook);
            self.inner.send(EngineEvent::Added(entry.info()));
            let has_to_wait = state.has_to_wait(&entry.record);
            let entry = state.downloads.entry(id).insert_entry(entry).into_mut();
            // A verified link may work only this once, so it does not queue.
            if verified && entry.record.state == DownloadState::Queued && !has_to_wait {
                self.inner.start(entry);
                self.inner.measure_regularly(&mut state);
            }
            self.inner.start_queued(&mut state);
            // Do not keep a server connection waiting for a free slot.
            if let Some(entry) = state.downloads.get_mut(&id) {
                entry.initial = None;
            }
            id
        };
        let _ = self.inner.save(id).await;
        // With the answer at hand, only the file has to be created now. That
        // settles its name, which callers of a verified add rely on.
        while verified && self.get(id)?.state == DownloadState::Connecting {
            if let Err(broadcast::error::RecvError::Closed) = events.recv().await {
                break;
            }
        }
        let info = self.get(id)?;
        if verified && info.state == DownloadState::Failed {
            self.remove(id, false).await?;
            return Err(Error::Rejected(info.error.unwrap_or_default()));
        }
        Ok((info, true))
    }

    async fn verify(
        &self,
        request: &AddRequest,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<(Response, Option<u64>)> {
        let source = self.inner.source(url.to_owned(), headers.to_vec());
        // Spawned because the timeout inside needs a Tokio context.
        let answer = self.inner.runtime.spawn(async move { source.get(Some((0, UNKNOWN_END)), None).await });
        let response = answer
            .await
            .map_err(|_| Error::Rejected("internal error".into()))?
            .map_err(|error| Error::Rejected(error.message))?;
        let length = announced_length(&response).map_err(|error| Error::Rejected(error.message))?;
        let encoded = |encoding: &str| !encoding.trim().eq_ignore_ascii_case("identity");
        if response.header("content-encoding").is_some_and(encoded) {
            // Whoever asked would unpack it and expects a different file.
            return Err(Error::Rejected("the server only sends the file compressed".into()));
        }
        match (request.expected_size, length) {
            (Some(expected), Some(length)) if expected != length => {
                let message = format!("the server offers {length} instead of {expected} bytes");
                return Err(Error::Rejected(message));
            }
            (Some(_), None) => {
                return Err(Error::Rejected("the server does not say how long the file is".into()));
            }
            _ => {}
        }
        let is_page = response.header("content-type").is_some_and(|kind| kind.starts_with("text/html"));
        let expects_page = request.filename.as_deref().is_none_or(|name| {
            let extension = Path::new(name).extension().and_then(|extension| extension.to_str());
            extension.is_none_or(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm" | "xhtml"))
        });
        if is_page && !expects_page {
            return Err(Error::Rejected("the server returned a web page instead of the file".into()));
        }
        Ok((response, length))
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<DownloadInfo> {
        self.inner.lock().downloads.values().map(Entry::info).collect()
    }

    pub fn get(&self, id: DownloadId) -> Result<DownloadInfo> {
        self.inner.lock().entry(id).map(|entry| entry.info())
    }

    /// Returns once the partial data and state are safely on disk, or when the drive takes too long. Then
    /// it is paused as soon as that has answered.
    pub async fn pause(&self, id: DownloadId) -> Result<DownloadInfo> {
        let was_moving = self.inner.lock().entry(id)?.cancel_copy();
        let _turn = self.inner.turn(id).await?;
        self.inner.stay(id);
        let was_unpacking = self.inner.stop_unpacking(&[id]).await;
        if was_unpacking || was_moving && self.get(id)?.state.has_file() {
            return self.get(id);
        }
        if !self.inner.lock().entry(id)?.record.state.can_pause() {
            return Err(Error::WrongState("only queued and running downloads can be paused"));
        }
        self.inner.lock().forget_wishes(&[id]);
        self.inner.stop(&[id], DownloadState::Paused).await;
        self.get(id)
    }

    /// Continues a paused, retries a failed, restarts a cancelled download. One that waits for its time
    /// need not do so any more.
    pub async fn resume(&self, id: DownloadId) -> Result<DownloadInfo> {
        let _turn = self.inner.turn(id).await?;
        let goes_on = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            let can_resume = entry.record.state.can_resume();
            let goes_on = entry.goes_on_after_all() | state.waive_plans(id)?;
            if !goes_on && !can_resume {
                return Err(Error::WrongState("this download is not paused, failed or cancelled"));
            }
            self.inner.start_queued(&mut state);
            goes_on
        };
        if goes_on {
            let _ = self.inner.save(id).await;
        } else {
            self.inner.enqueue(&[id]).await;
        }
        self.get(id)
    }

    /// Stops and deletes the partial data, but keeps the entry.
    pub async fn cancel(&self, id: DownloadId) -> Result<DownloadInfo> {
        let was_moving = self.inner.lock().entry(id)?.cancel_copy();
        let _turn = self.inner.turn(id).await?;
        self.inner.stay(id);
        let was_unpacking = self.inner.stop_unpacking(&[id]).await;
        if was_unpacking || was_moving && self.get(id)?.state.has_file() {
            return self.get(id);
        }
        if !self.inner.lock().entry(id)?.record.state.can_cancel() {
            return Err(Error::WrongState("this download is already finished"));
        }
        self.inner.stop_for_good(&[id]).await?;
        let torrents = self.inner.torrent_places(&[id]).await;
        let leftovers = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            // It may have finished just before it could be stopped.
            if entry.record.state == DownloadState::Completed {
                return Err(Error::WrongState("this download is already finished"));
            }
            let copy = entry.record.take_copy();
            let part = entry.record.own_part();
            entry.record.forget_progress();
            entry.record.state = DownloadState::Cancelled;
            entry.record.error = None;
            entry.record.finished_at = Some(now());
            self.inner.send(EngineEvent::Updated(entry.info()));
            part.into_iter().chain(copy).collect()
        };
        let _ = self.inner.save(id).await;
        // Whatever is there belongs to something unfinished.
        self.inner.delete_torrents(torrents, true).await?;
        self.inner.forget_resume(id).await;
        self.inner.delete_files(leftovers).await?;
        self.get(id)
    }

    /// Forgets the download. Partial data is always deleted, a finished file
    /// only with `delete_file`.
    pub async fn remove(&self, id: DownloadId, delete_file: bool) -> Result<()> {
        self.inner.lock().entry(id)?.cancel_copy();
        let _turn = self.inner.turn(id).await?;
        self.inner.lock().entry(id)?;
        self.inner.remove(&[id], delete_file).await
    }

    pub async fn set_speed_limit(&self, id: DownloadId, bytes_per_second: u64) -> Result<DownloadInfo> {
        let info = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            entry.record.speed_limit = bytes_per_second;
            if let Some(live) = &entry.live {
                live.shared.limiter.set_rate(bytes_per_second);
            }
            let info = entry.info();
            self.inner.send(EngineEvent::Updated(info.clone()));
            info
        };
        let _ = self.inner.save(id).await;
        Ok(info)
    }

    pub async fn set_priority(&self, id: DownloadId, priority: Priority) -> Result<DownloadInfo> {
        let info = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            entry.record.priority = priority;
            self.inner.send(EngineEvent::Updated(entry.info()));
            self.inner.start_queued(&mut state);
            state.entry(id)?.info()
        };
        let _ = self.inner.save(id).await;
        Ok(info)
    }

    pub async fn pause_all(&self) -> Result<()> {
        let _all = self.inner.changes.read().await;
        let ids = self.inner.ids_where(DownloadState::can_pause);
        self.inner.lock().forget_wishes(&ids);
        self.inner.stop(&ids, DownloadState::Paused).await;
        Ok(())
    }

    /// Paused downloads only; failed and cancelled ones stay as they are.
    pub async fn resume_all(&self) -> Result<()> {
        let _all = self.inner.changes.read().await;
        for entry in self.inner.lock().downloads.values_mut() {
            entry.goes_on_after_all();
        }
        let ids = self.inner.ids_where(|state| state == DownloadState::Paused);
        self.inner.enqueue(&ids).await;
        Ok(())
    }

    /// Drops completed, failed and cancelled entries; finished files stay.
    pub async fn clear_finished(&self) -> Result<()> {
        let _all = self.inner.changes.read().await;
        // Somebody may be starting one of them again, or still be deleting what is left of it.
        let (ids, _turns): (Vec<_>, Vec<_>) = {
            let state = self.inner.lock();
            let finished = state
                .downloads
                .values()
                .filter(|entry| entry.record.state.is_finished())
                .filter(|entry| entry.unpacking.is_none() && !entry.is_moving());
            finished
                .filter_map(|entry| Some((entry.record.id, entry.turn.clone().try_lock_owned().ok()?)))
                .unzip()
        };
        self.inner.remove(&ids, false).await
    }

    pub fn settings(&self) -> Settings {
        self.inner.lock().settings.clone()
    }

    /// Takes effect immediately, including on running downloads.
    pub async fn update_settings(&self, patch: SettingsPatch) -> Result<Settings> {
        let patch = checks::checked(patch)?;
        if let Some(directory) = patch.download_dir.clone() {
            if !directory.is_absolute() {
                return Err(Error::Invalid("the download folder must be an absolute path".into()));
            }
            run_blocking(&self.inner.runtime, move || fs::create_dir_all(directory))
                .await
                .map_err(|error| Error::Invalid(format!("cannot use this download folder: {error}")))?;
        }
        let proxies = patch.github_proxies.map(checked_proxies).transpose()?;
        if let Some(proxy) = &patch.proxy {
            net::check_settings(proxy).map_err(Error::Invalid)?;
        }
        let settings = {
            let mut state = self.inner.lock();
            let settings = &mut state.settings;
            settings.download_dir = patch.download_dir.unwrap_or(settings.download_dir.clone());
            settings.connections = patch.connections.unwrap_or(settings.connections);
            settings.max_concurrent = patch.max_concurrent.unwrap_or(settings.max_concurrent);
            settings.speed_limit = patch.speed_limit.unwrap_or(settings.speed_limit);
            settings.max_retries = patch.max_retries.unwrap_or(settings.max_retries);
            settings.use_mirrors = patch.use_mirrors.unwrap_or(settings.use_mirrors);
            settings.github_proxies = proxies.unwrap_or(std::mem::take(&mut settings.github_proxies));
            settings.upload_limit = patch.upload_limit.unwrap_or(settings.upload_limit);
            settings.seed_ratio = patch.seed_ratio.unwrap_or(settings.seed_ratio);
            settings.torrent_port = patch.torrent_port.unwrap_or(settings.torrent_port);
            settings.torrent_upnp = patch.torrent_upnp.unwrap_or(settings.torrent_upnp);
            settings.extra_trackers = patch.extra_trackers.unwrap_or(settings.extra_trackers);
            settings.sort_into_folders = patch.sort_into_folders.unwrap_or(settings.sort_into_folders);
            settings.unpack = patch.unpack.unwrap_or(settings.unpack);
            settings.delete_unpacked = patch.delete_unpacked.unwrap_or(settings.delete_unpacked);
            settings.download_hours = patch.download_hours.unwrap_or(settings.download_hours);
            settings.slow_hours = patch.slow_hours.unwrap_or(settings.slow_hours);
            settings.slow_now = patch.slow_now.unwrap_or(settings.slow_now);
            settings.slow_limit = patch.slow_limit.unwrap_or(settings.slow_limit);
            settings.keep_awake = patch.keep_awake.unwrap_or(settings.keep_awake);
            settings.start_at_login = patch.start_at_login.unwrap_or(settings.start_at_login);
            if let Some(tracker_lists) = patch.tracker_lists {
                settings.tracker_lists = tracker_lists;
            }
            if let Some(proxy) = patch.proxy {
                settings.proxy = proxy;
            }
            if let Some(categories) = patch.categories {
                settings.categories = categories;
            }
            if let Some(run_after) = patch.run_after {
                settings.run_after = run_after;
            }
            if let Some(media) = patch.media {
                settings.media = media;
            }
            clamp(settings);
            let settings = settings.clone();
            self.inner.torrents.follow(&settings);
            self.inner.transport.set_proxy(&settings.proxy);
            self.inner.send(EngineEvent::Settings(settings.clone()));
            self.inner.start_queued(&mut state);
            settings
        };
        let inner = self.inner.clone();
        run_blocking(&self.inner.runtime, move || {
            let _lane = inner.save_lanes[0].lock().unwrap();
            let store = inner.store.read().unwrap();
            let current = inner.lock().settings.clone();
            store.save_settings(&current)
        })
        .await?;
        Ok(settings)
    }

    /// The current state plus every event after it. A receiver that lags
    /// should call this again.
    pub fn subscribe(&self) -> (Snapshot, broadcast::Receiver<EngineEvent>) {
        let state = self.inner.lock();
        let snapshot = Snapshot {
            downloads: state.downloads.values().map(Entry::info).collect(),
            settings: state.settings.clone(),
            status: state.plans.status.clone(),
        };
        (snapshot, self.inner.events.subscribe())
    }

    /// Whether anything is running, queued or planned.
    pub fn is_busy(&self) -> bool {
        let state = self.inner.lock();
        state.plans.status.when_done_at.is_some()
            || state.downloads.values().any(|entry| {
                entry.record.state.can_pause()
                    || entry.unpacking.is_some()
                    || entry.is_moving()
                    || entry.awaits_link()
            })
    }

    /// For devices that lose their network. All transfers stop, and none starts
    /// until `release`. Meanwhile the downloads are back in the queue, with
    /// their progress and place, and do not use up their retries.
    pub async fn hold(&self) {
        let _all = self.inner.changes.write().await;
        let ended = {
            let mut state = self.inner.lock();
            state.held = true;
            state.requeue_running()
        };
        self.inner.wait_for(ended).await;
    }

    pub fn release(&self) {
        let mut state = self.inner.lock();
        state.held = false;
        self.inner.start_queued(&mut state);
    }

    /// Stops all transfers and saves progress. Downloads that were running or
    /// queued continue on the next `open`.
    pub async fn shutdown(&self) {
        self.inner.wait_for(self.inner.begin_shutdown()).await;
        // What has ended by itself a moment before is not among those.
        let (ending, patience) = (self.inner.ending.clone(), self.inner.timing.ending);
        let saved = async move { timeout(patience, ending.write_owned()).await.is_ok() };
        let _ = self.inner.runtime.spawn(saved).await;
        self.inner.save_statistics().await;
        let inner = self.inner.clone();
        // The state may be opened again from here on, even while clones of this engine exist.
        let _ = self.inner.runtime.spawn_blocking(move || inner.store.write().unwrap().close()).await;
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// It may be gone when the turn comes.
    async fn turn(&self, id: DownloadId) -> Result<Turn> {
        let own = self.lock().entry(id)?.turn.clone();
        Ok(Turn { _own: own.lock_owned().await, all: Some(self.changes.clone().read_owned().await) })
    }

    /// Call with the state locked, so that events arrive in the right order.
    fn send(&self, event: EngineEvent) {
        // Fails only while nobody listens.
        let _ = self.events.send(event);
    }

    fn source(&self, url: String, headers: Vec<(String, String)>) -> Source {
        Source::new(self.transport.clone(), url, headers, self.timing.clone())
            .with_logins(self.logins.clone())
    }

    /// The mirrors are not used before they have been tested.
    fn sources(&self, origin: Arc<Source>, mirrors: &[Mirror], distrusts_mirrors: bool) -> Sources {
        let mut sources = Sources::new(origin);
        for mirror in mirrors {
            let source = self.fetcher(mirror.public_only).source(&mirror.url, &[]);
            let index = sources.add(Arc::new(source), mirror.role, mirror.is_announced);
            if mirror.is_refused {
                sources.refuse(index, mirror.note.clone().unwrap_or_default());
            } else if distrusts_mirrors {
                sources.leave_out(index, Some("Not used any more, because the file was damaged".to_owned()));
            }
        }
        sources
    }

    fn fetcher(&self, public_only: bool) -> Fetcher {
        Fetcher { transport: self.transport.clone(), timing: self.timing.clone(), public_only }
    }

    fn ids_where(&self, filter: impl Fn(DownloadState) -> bool) -> Vec<DownloadId> {
        let state = self.lock();
        state
            .downloads
            .values()
            .filter(|entry| filter(entry.record.state))
            .map(|entry| entry.record.id)
            .collect()
    }

    /// Fills free slots from the queue.
    fn start_queued(self: &Arc<Self>, state: &mut State) {
        self.follow_plans(state);
        self.start_seeding(state);
        while !state.shutting_down && !state.held {
            let active = state.downloads.values().filter(|entry| entry.record.state.is_active()).count();
            let next = state
                .downloads
                .values()
                .filter(|entry| entry.record.state == DownloadState::Queued && entry.live.is_none())
                .filter(|entry| !entry.is_moving() && !state.has_to_wait(&entry.record))
                .filter(|entry| !state.waits_for_trial(&entry.record))
                .min_by_key(|entry| {
                    // Among those that have yielded, the priority would always bring back the same one.
                    let priority = (!entry.has_yielded).then_some(entry.record.priority);
                    (Reverse(priority), entry.record.queue_position)
                })
                .map(|entry| (entry.record.id, entry.record.priority, entry.has_yielded));
            let Some((id, priority, has_yielded)) = next else { return };
            if active >= state.settings.max_concurrent as usize {
                if !has_yielded {
                    state.make_way(priority);
                }
                return;
            }
            if let Ok(entry) = state.entry(id) {
                self.start(entry);
            }
            self.measure_regularly(state);
        }
    }

    /// Complete torrents need no place in the queue.
    fn start_seeding(self: &Arc<Self>, state: &mut State) {
        if state.shutting_down || state.held {
            return;
        }
        let is_resting = |entry: &&Entry| {
            entry.record.state == DownloadState::Seeding
                && entry.live.is_none()
                && !entry.is_moving()
                && !state.has_to_wait(&entry.record)
        };
        let ids: Vec<_> = state.downloads.values().filter(is_resting).map(|entry| entry.record.id).collect();
        for id in &ids {
            if state.downloads.get(id).is_some_and(|entry| state.waits_for_trial(&entry.record)) {
                continue;
            }
            if let Some(entry) = state.downloads.get_mut(id) {
                self.start(entry);
            }
        }
        if !ids.is_empty() {
            self.measure_regularly(state);
        }
    }

    fn start(self: &Arc<Self>, entry: &mut Entry) {
        entry.record.starts = entry.record.starts.saturating_add(1);
        if entry.record.torrent.is_some() {
            return self.start_torrent(entry);
        }
        if entry.record.media.is_some() {
            return self.start_media(entry);
        }
        let id = entry.record.id;
        let record = &entry.record;
        let origin = self.source(record.url.clone(), record.headers.clone());
        let sources = self.sources(Arc::new(origin), &record.mirrors, record.distrusts_mirrors);
        let shared = Arc::new(Shared::new(&record.spans, &record.foreign, sources, record.speed_limit));
        let initial = entry.initial.take();
        let (stop, stopped) = watch::channel(false);
        let (running, ended) = watch::channel(());
        entry.live = Some(Live {
            saved_before: entry.record.downloaded(),
            ..Live::new(shared.clone(), stop, ended, entry.record.active_seconds)
        });
        entry.record.state = DownloadState::Connecting;
        entry.record.error = None;
        entry.record.link.needs_new = false;
        entry.record.finished_at = None;
        self.send(EngineEvent::Updated(entry.info()));

        let inner = self.clone();
        self.runtime.spawn(async move {
            // The start has to be known before anything can go wrong.
            let _ = inner.save(id).await;
            let handle = Handle { inner: inner.clone(), id };
            let transfer = Transfer::new(handle, shared, inner.limiter.clone(), stopped);
            let outcome = match transfer.run(initial).await {
                Outcome::Torrent(response) => match inner.turn_into_torrent(id, *response).await {
                    Ok(()) => inner.queue_again(id),
                    Err(error) => Outcome::Failed(error.to_string()),
                },
                outcome => outcome,
            };
            inner.ended(id, outcome).await;
            drop(running);
        });
    }

    async fn ended(self: &Arc<Self>, id: DownloadId, outcome: Outcome) {
        let _ending = self.ending.read().await;
        {
            let mut state = self.lock();
            let received = state.entry(id).map_or(0, |entry| entry.measure(Instant::now()));
            state.received_since += received;
            if matches!(outcome, Outcome::Completed) {
                state.statistics.count(now(), 0, 0, 1);
            }
            let unpacks = state.downloads.get(&id).is_some_and(|entry| state.is_to_unpack(&entry.record));
            let deletes = state.settings.delete_unpacked;
            if let Some(entry) = state.downloads.get_mut(&id) {
                let then = entry.live.take().map_or(DownloadState::Paused, |live| live.then);
                let record = &mut entry.record;
                (record.error, record.starts) = (None, 0);
                match outcome {
                    Outcome::Completed => {
                        record.state = DownloadState::Completed;
                        record.finished_at = Some(now());
                        // First to its folder, and then unpacked there.
                        if entry.record.link.move_later.is_some() {
                            self.move_next(entry);
                        } else if unpacks {
                            self.start_unpacking(entry, deletes);
                        }
                        entry.record.forget_secrets();
                    }
                    Outcome::Stopped | Outcome::Torrent(_) => record.state = then,
                    Outcome::Failed(message) => {
                        record.state = DownloadState::Failed;
                        record.finished_at = Some(now());
                        record.error = Some(message);
                    }
                }
                self.send(EngineEvent::Updated(entry.info()));
            }
            self.start_queued(&mut state);
        }
        let _ = self.save(id).await;
    }

    /// It goes on as something else, at the same place in the queue.
    fn queue_again(&self, id: DownloadId) -> Outcome {
        if let Some(live) = self.lock().downloads.get_mut(&id).and_then(|entry| entry.live.as_mut())
            && !*live.stop.borrow()
        {
            live.then = DownloadState::Queued;
        }
        Outcome::Stopped
    }

    /// Stops downloads and waits for them. Queued ones change state at once,
    /// so that none of them takes over a slot that is just becoming free.
    /// False if one of them still waits for its drive. It ends as intended when that answers.
    async fn stop(self: &Arc<Self>, ids: &[DownloadId], then: DownloadState) -> bool {
        let mut ended = Vec::new();
        {
            let mut state = self.lock();
            for id in ids {
                let Some(entry) = state.downloads.get_mut(id) else { continue };
                if let Some(live) = &mut entry.live {
                    live.then = then;
                    let _ = live.stop.send(true);
                    ended.push(live.ended.clone());
                } else if entry.record.state == DownloadState::Seeding {
                    entry.record.state = DownloadState::Completed;
                    self.send(EngineEvent::Updated(entry.info()));
                } else if entry.record.waits_elsewhere() {
                    entry.record.state = then;
                    entry.record.handed_over = false;
                    self.send(EngineEvent::Updated(entry.info()));
                }
            }
        }
        if !self.wait_for(ended).await {
            return false;
        }
        self.follow_plans(&mut self.lock());
        let _ = self.save_all(ids).await;
        true
    }

    /// Before the files are deleted, which nobody may write to any more.
    async fn stop_for_good(self: &Arc<Self>, ids: &[DownloadId]) -> Result<()> {
        self.stop_unpacking(ids).await;
        let is_unpacking = {
            let state = self.lock();
            ids.iter().filter_map(|id| state.downloads.get(id)).any(|entry| entry.unpacking.is_some())
        };
        if !is_unpacking && self.stop(ids, DownloadState::Cancelled).await {
            return Ok(());
        }
        let message = "the drive with this file does not respond. Try again when it does";
        Err(Error::Io(io::Error::new(io::ErrorKind::TimedOut, message)))
    }

    async fn enqueue(self: &Arc<Self>, ids: &[DownloadId]) {
        {
            let mut state = self.lock();
            for id in ids {
                let queue_position = state.take_queue_position();
                let Some(entry) = state.downloads.get_mut(id) else { continue };
                entry.record.state = DownloadState::Queued;
                entry.record.error = None;
                entry.record.finished_at = None;
                entry.record.queue_position = queue_position;
                (entry.dry_spells, entry.has_yielded) = (0, false);
                entry.awaits_until = None;
                self.send(EngineEvent::Updated(entry.info()));
            }
            self.start_queued(&mut state);
        }
        let _ = self.save_all(ids).await;
    }

    async fn remove(self: &Arc<Self>, ids: &[DownloadId], delete_files: bool) -> Result<()> {
        self.stop_for_good(ids).await?;
        let torrents = self.torrent_places(ids).await;
        let mut files = Vec::new();
        {
            let mut state = self.lock();
            for id in ids {
                let Some(mut entry) = state.downloads.remove(id) else { continue };
                files.extend(entry.record.take_copy());
                files.extend(entry.record.own_part());
                let is_file = entry.record.torrent.is_none()
                    && entry.record.state == DownloadState::Completed
                    && !entry.record.plan.is_file_gone;
                if delete_files && is_file {
                    files.push(Leftover::File(entry.record.directory.join(&entry.record.filename)));
                }
                self.send(EngineEvent::Removed(*id));
            }
            self.follow_plans(&mut state);
        }
        let _ = self.save_all(ids).await;
        self.delete_torrents(torrents, delete_files).await?;
        self.delete_files(files).await
    }

    /// One change of a download at a time gets to the disk.
    fn lane(&self, id: DownloadId) -> MutexGuard<'_, ()> {
        self.save_lanes[id as usize % SAVE_LANES].lock().unwrap()
    }

    fn begin_shutdown(&self) -> Vec<watch::Receiver<()>> {
        let mut state = self.lock();
        state.shutting_down = true;
        self.planner.notify_one();
        for entry in state.downloads.values() {
            entry.cancel_copy();
        }
        let unpacking = state.downloads.values().filter_map(|entry| Some(entry.unpacking.as_ref()?.stop()));
        let mut ended: Vec<_> = unpacking.collect();
        ended.extend(state.requeue_running());
        ended
    }

    /// False if that takes too long.
    async fn wait_for(&self, ended: Vec<watch::Receiver<()>>) -> bool {
        if ended.is_empty() {
            return true;
        }
        let all = async {
            for mut ended in ended {
                while ended.changed().await.is_ok() {}
            }
        };
        // Spawned because the caller may be outside of Tokio, which `sleep` does not survive.
        let patience = self.timing.ending;
        let mut too_long = JoinSet::new();
        too_long.spawn_on(async move { sleep(patience).await }, &self.runtime);
        tokio::select! {
            () = all => true,
            _ = too_long.join_next() => false,
        }
    }

    async fn save(self: &Arc<Self>, id: DownloadId) -> io::Result<()> {
        self.save_all(&[id]).await
    }

    /// Writes the latest version of each download, or deletes its file if it is gone.
    /// Problems are logged, so callers that can live with an older state may ignore them.
    async fn save_all(self: &Arc<Self>, ids: &[DownloadId]) -> io::Result<()> {
        let save = |id: DownloadId| {
            let inner = self.clone();
            self.runtime.spawn_blocking(move || {
                // Cloned while the lane is locked, so an older version never replaces a newer one.
                let _lane = inner.lane(id);
                let store = inner.store.read().unwrap();
                let record = inner.lock().downloads.get(&id).map(Entry::record_to_save);
                match record {
                    Some(record) => store.save_download(record),
                    None => store.delete_download(id),
                }
            })
        };
        let saves: Vec<_> = ids.iter().map(|&id| (id, save(id))).collect();
        let mut outcome = Ok(());
        for (id, save) in saves {
            if let Err(error) = joined(save.await) {
                eprintln!("cannot save the state of download {id}: {error}");
                outcome = Err(match error {
                    Error::Io(error) => error,
                    other => io::Error::other(other),
                });
            }
        }
        if self.logins.has_changed() {
            let _ = self.save_logins().await;
        }
        outcome
    }

    async fn delete_files(&self, files: Vec<Leftover>) -> Result<()> {
        run_blocking(&self.runtime, move || files.iter().try_for_each(Leftover::delete)).await
    }
}

impl State {
    fn entry(&mut self, id: DownloadId) -> Result<&mut Entry> {
        self.downloads.get_mut(&id).ok_or(Error::NotFound(id))
    }

    fn take_queue_position(&mut self) -> u64 {
        self.next_queue_position += 1;
        self.next_queue_position - 1
    }

    /// Sends the least important running download back into the queue, if it is less important than
    /// `priority` and loses nothing by that.
    fn make_way(&mut self, priority: Priority) {
        // One that is ending already leaves its place soon, and nobody else may decide what becomes of it.
        if self.downloads.values().any(|entry| entry.live.as_ref().is_some_and(Live::is_ending)) {
            return;
        }
        let least = self
            .downloads
            .values_mut()
            .filter(|entry| entry.record.priority < priority)
            .filter(|entry| match (&entry.record.torrent, &entry.record.media) {
                (Some(_), _) => entry.record.state.is_active(),
                (_, Some(media)) => entry.can_stop_media(media),
                _ => {
                    entry.record.state == DownloadState::Downloading
                        && entry.record.remote.as_ref().is_some_and(|remote| remote.ranges)
                }
            })
            .filter_map(|entry| {
                Some((entry.record.priority, entry.record.queue_position, entry.live.as_mut()?))
            })
            .min_by_key(|(priority, position, _)| (*priority, Reverse(*position)));
        if let Some((_, _, live)) = least {
            live.then = DownloadState::Queued;
            let _ = live.stop.send(true);
        }
    }

    /// Stops all transfers and tells when each has ended.
    fn requeue_running(&mut self) -> Vec<watch::Receiver<()>> {
        let live = self.downloads.values_mut().filter_map(|entry| entry.live.as_mut());
        live.map(|live| {
            // Somebody may be pausing or removing it right now.
            if !live.is_ending() {
                live.then = DownloadState::Queued;
            }
            let _ = live.stop.send(true);
            live.ended.clone()
        })
        .collect()
    }
}

impl Entry {
    fn new(record: Record, initial: Option<Response>, outlook: &Arc<planning::Outlook>) -> Self {
        Self {
            note: outlook.note(&record),
            outlook: outlook.clone(),
            unpacking: None,
            record,
            turn: Arc::default(),
            history: History::default(),
            upload_history: History::default(),
            live: None,
            initial,
            peers: Vec::new(),
            facts: None,
            insight: None,
            dry_spells: 0,
            has_yielded: false,
            awaits_until: None,
            copied: None,
            moves_next: false,
        }
    }

    /// Without what [`planning::Outlook`] adds.
    fn plain_info(&self) -> DownloadInfo {
        let record = &self.record;
        if let Some(torrent) = &record.torrent {
            return self.torrent_info(torrent);
        }
        if let Some(media) = &record.media {
            return self.media_info(media);
        }
        let total = record.remote.as_ref().and_then(|remote| remote.total);
        let checked = self.live.as_ref().map(|live| live.shared.checked.load(Ordering::Relaxed));
        let (downloaded, connections, speed) = match &self.live {
            Some(_) if checked.is_some_and(|checked| checked < u64::MAX) => (checked.unwrap_or(0), 0, 0),
            Some(live) => (
                live.shared.segments.lock().unwrap().received(),
                live.shared.connections.load(Ordering::Relaxed),
                live.shared.speed.load(Ordering::Relaxed),
            ),
            None => (record.downloaded(), 0, 0),
        };
        let sources = self.live.as_ref().map_or(0, |live| live.shared.sources.lock().unwrap().active());
        let eta_seconds =
            total.filter(|_| speed > 0).map(|total| total.saturating_sub(downloaded).div_ceil(speed));
        let (state, total, downloaded, note) = match self.copy_progress() {
            Some((copied, total)) => (DownloadState::Processing, Some(total), copied, Some(MOVING)),
            None => (record.state, total, downloaded, None),
        };
        let text = display_text(&TextInput {
            state,
            total,
            downloaded,
            speed,
            eta_seconds,
            error: record.error.as_deref(),
            uploaded: 0,
            upload_speed: 0,
            note,
        });
        DownloadInfo {
            id: record.id,
            url: record.url.clone(),
            filename: record.filename.clone(),
            directory: record.link.move_later.clone().unwrap_or_else(|| record.directory.clone()),
            state,
            total,
            downloaded,
            speed,
            eta_seconds,
            connections,
            resumable: record.remote.as_ref().map(|remote| remote.ranges),
            speed_limit: record.speed_limit,
            error: record.error.clone(),
            created_at: record.created_at,
            finished_at: record.finished_at,
            kind: Kind::Http,
            priority: record.priority,
            sources: sources as u32,
            uploaded: 0,
            upload_speed: 0,
            verified: record.verified,
            category: None,
            start_at: None,
            page: record.link.page.clone(),
            needs_new_link: record.link.needs_new,
            awaits_link: self.awaits_link(),
            is_page: record.link.is_page,
            unpacked: None,
            text,
        }
    }
}

/// A running transfer's access to its own entry.
#[derive(Clone)]
pub(crate) struct Handle {
    inner: Arc<Inner>,
    id: DownloadId,
}

impl Handle {
    pub fn record<T>(&self, change: impl FnOnce(&mut Record) -> T) -> T {
        let mut state = self.inner.lock();
        let entry = state.downloads.get_mut(&self.id).expect("entries stay until their transfer has ended");
        change(&mut entry.record)
    }

    /// Reserves a partial file name unless another download in this folder has
    /// it. That one may not have created its file yet.
    pub fn claim_part(&self, name: String, part: String) -> bool {
        let mut state = self.inner.lock();
        let Some(directory) = state.downloads.get(&self.id).map(|entry| entry.record.directory.clone())
        else {
            return false;
        };
        let taken = state.is_claimed(self.id, &directory, &part);
        if !taken && let Some(entry) = state.downloads.get_mut(&self.id) {
            entry.record.filename = name;
            entry.record.filename_fixed = true;
            entry.record.part = Some(part);
        }
        !taken
    }

    /// The folder for a file with this name. Call before creating it.
    pub fn settle_directory(&self, name: &str) -> PathBuf {
        let mut state = self.inner.lock();
        state.settle_directory(self.id, name).expect("entries stay until their transfer has ended")
    }

    pub fn set_state(&self, state: DownloadState, error: Option<String>) {
        self.record(|record| {
            record.state = state;
            record.error = error;
        });
        self.emit();
    }

    pub fn emit(&self) {
        if let Some(entry) = self.inner.lock().downloads.get(&self.id) {
            self.inner.send(EngineEvent::Updated(entry.info()));
        }
    }

    pub async fn save(&self) -> io::Result<()> {
        self.inner.save(self.id).await
    }

    /// It may have been removed in the meantime.
    pub async fn save_if_known(&self) {
        if self.inner.lock().downloads.contains_key(&self.id) {
            let _ = self.save().await;
        }
    }

    pub fn fetcher(&self, public_only: bool) -> Fetcher {
        self.inner.fetcher(public_only)
    }

    pub fn github(&self) -> Arc<GitHub> {
        self.inner.github.clone()
    }

    /// Changes the mirrors in the record and those in use together, since parts of the file refer to
    /// them by their place.
    pub fn change_mirrors(&self, shared: &Shared, change: impl FnOnce(&mut Record)) {
        self.record(|record| {
            change(record);
            let mut sources = shared.sources.lock().unwrap();
            let origin = sources.members()[0].source.clone();
            *sources = self.inner.sources(origin, &record.mirrors, record.distrusts_mirrors);
        });
    }

    pub fn settings(&self) -> Settings {
        self.inner.lock().settings.clone()
    }

    /// Whether the answer is to be continued as a torrent.
    pub fn is_torrent(&self, response: &Response) -> bool {
        self.inner.is_torrent(response)
    }

    pub fn connections(&self) -> u32 {
        let state = self.inner.lock();
        let Some(entry) = state.downloads.get(&self.id) else { return 1 };
        let wanted = entry.record.connections.unwrap_or(state.settings.connections);
        let is_outranked = state.is_outranked(self.id);
        if is_outranked { wanted.min(OUTRANKED_CONNECTIONS) } else { wanted }
    }
}

/// Brings a record from a previous run into a state to continue from. True if it held more than it should, as
/// the first versions kept passwords.
fn recover(record: &mut Record) -> bool {
    let has_secrets = record.has_needless_secrets();
    if has_secrets {
        record.trim_referrer();
        if record.state == DownloadState::Completed {
            record.forget_secrets();
        }
    }
    go_on(record);
    has_secrets
}

fn go_on(record: &mut Record) {
    record.finish_move();
    if record.state.is_active() && !record.handed_over {
        record.state = DownloadState::Queued;
    }
    record.give_up_after_crashes();
    if !record.finalizing {
        return;
    }
    record.finalizing = false;
    if record.media.is_some() {
        return media::recover(record);
    }
    let target = record.directory.join(&record.filename);
    let part_is_gone = record.part_path().is_some_and(|part| !part.exists());
    if part_is_gone && fs::metadata(target).is_ok_and(|file| file.len() == record.downloaded()) {
        record.state = DownloadState::Completed;
        record.part = None;
        record.forget_secrets();
        record.finished_at = Some(now());
    }
}

fn clamp(settings: &mut Settings) {
    settings.connections = settings.connections.clamp(1, Settings::MAX_CONNECTIONS);
    settings.max_concurrent = settings.max_concurrent.clamp(1, Settings::MAX_CONCURRENT);
    settings.max_retries = settings.max_retries.min(Settings::MAX_RETRIES);
    settings.seed_ratio = settings.seed_ratio.min(Settings::MAX_SEED_RATIO);
}

/// Without a slash at the end, since the address of the file follows.
fn checked_proxies(proxies: Vec<String>) -> Result<Vec<String>> {
    if proxies.len() > Settings::MAX_GITHUB_PROXIES {
        return Err(Error::Invalid(format!("at most {} proxies are possible", Settings::MAX_GITHUB_PROXIES)));
    }
    let checked = |proxy: String| match url::Url::parse(proxy.trim()) {
        Ok(url)
            if url.scheme() == "https"
                && url.username().is_empty()
                && url.query().is_none()
                && url.fragment().is_none() =>
        {
            Ok(url.as_str().trim_end_matches('/').to_owned())
        }
        _ => Err(Error::Invalid(format!("{} is not an https address", proxy.trim()))),
    };
    proxies.into_iter().map(checked).collect()
}

fn checked_mirrors(urls: &[String], url: &str) -> Result<Vec<Mirror>> {
    if urls.len() > MAX_MIRRORS {
        return Err(Error::Invalid(format!("at most {MAX_MIRRORS} mirrors are possible")));
    }
    let mut mirrors: Vec<Mirror> = Vec::new();
    for text in urls.iter().filter(|text| !text.trim().is_empty()) {
        let mirror =
            addresses::parse(text).map_err(|error| Error::Invalid(format!("{}: {error}", text.trim())))?;
        if has_credentials(&mirror) {
            return Err(Error::Invalid("the address of a mirror must not contain a password".into()));
        }
        if mirror != url && mirrors.iter().all(|known| known.url != mirror) {
            mirrors.push(Mirror::new(mirror, SourceRole::Mirror, false));
        }
    }
    Ok(mirrors)
}

/// The page that a client names, in whichever way.
fn referring_page(request: &AddRequest) -> Option<&str> {
    let own = request.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("referer"));
    let page = request.referrer.as_deref().filter(|page| !page.is_empty());
    page.or(own.map(|(_, page)| page.as_str()))
}

/// The headers to send, with those that belong to the engine left out.
fn request_headers(request: &AddRequest) -> Result<Vec<(String, String)>> {
    let referrer = referring_page(request).and_then(|page| addresses::referrer_for(page, &request.url));
    let special = [
        ("User-Agent", request.user_agent.clone()),
        ("Referer", referrer),
        ("Cookie", request.cookies.clone()),
    ];
    let mut headers: Vec<(String, String)> = special
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value.filter(|value| !value.is_empty())?)))
        .collect();
    for (name, value) in &request.headers {
        let known =
            |list: &[(String, String)]| list.iter().any(|(other, _)| other.eq_ignore_ascii_case(name));
        let lower = name.to_ascii_lowercase();
        if !RESERVED_HEADERS.contains(&lower.as_str()) && lower != "referer" && !known(&headers) {
            headers.push((name.clone(), value.trim().to_owned()));
        }
    }
    for (name, value) in &headers {
        let valid = hyper::header::HeaderName::from_bytes(name.as_bytes()).is_ok()
            && hyper::header::HeaderValue::from_str(value).is_ok();
        if !valid {
            return Err(Error::Invalid(format!("the {} header is not valid", name.escape_debug())));
        }
    }
    Ok(headers)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

async fn run_blocking<T: Send + 'static>(
    runtime: &runtime::Handle,
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T> {
    joined(runtime.spawn_blocking(work).await)
}

fn joined<T>(result: std::result::Result<io::Result<T>, JoinError>) -> Result<T> {
    match result {
        Ok(result) => Ok(result?),
        Err(error) => Err(Error::Io(io::Error::other(error))),
    }
}
