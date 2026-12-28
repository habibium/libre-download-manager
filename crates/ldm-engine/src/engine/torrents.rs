//! Torrents in the list and the queue. Moving their data is up to a [`TorrentClient`].

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use std::{fs, io};

use ldm_types::format::{TextInput, display_text};
use ldm_types::{
    AddRequest, DownloadDetails, DownloadId, DownloadInfo, DownloadState, EngineEvent, IfKnown, Kind,
    Settings, TorrentDetails, TorrentPreview,
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval, timeout};
use url::Url;

use super::{Engine, Entry, Inner, Live, State, now, run_blocking};
use crate::error::Error;
use crate::links;
use crate::sources::Sources;
use crate::store::{Attachment, Record};
use crate::torrent::{
    RunningTorrent, TorrentClient, TorrentFacts, TorrentHost, TorrentInsight, TorrentJob, TorrentNetwork,
    TorrentOutcome, TorrentPhase, TorrentPlace, TorrentSettings, TorrentTraffic,
};
use crate::transfer::{SpeedMeter, suggested_name};
use crate::transport::Response;
use crate::worker::{Shared, stopped};
use crate::{Result, disk, filename};

/// Above the size of any `.torrent` file that a client may send.
const MAX_CONTENT: usize = 16 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
/// For the list of files behind a magnet link.
const INSPECT_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_PREVIEWS: usize = 4;
const PREVIEW_LIFE: Duration = Duration::from_secs(30 * 60);
const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);
const SEEDING_INTERVAL: Duration = Duration::from_secs(1);
/// Sources of a torrent while a download with a higher priority is running.
const OUTRANKED_SOURCES: u32 = 2;
const MAX_NUMBER: u32 = 9999;

const NOBODY: &str = "nobody who has this file is online right now";
const NOT_READY: &str = "nobody who is online has the missing parts right now";
const CONTENT_GONE: &str = "the torrent file is gone, add it once more";
const UNSUPPORTED: &str = "this version cannot download torrents";

/// How long a torrent waits for others.
#[derive(Debug, Clone)]
pub struct TorrentPatience {
    /// Without any data, a download counts this as one attempt. After the first one it lets waiting
    /// downloads go first, after `Settings::max_retries` it fails.
    pub download: Duration,
    /// Without anybody who wants data, a complete torrent stops being sent.
    pub seeding: Duration,
}

impl Default for TorrentPatience {
    fn default() -> Self {
        Self { download: Duration::from_secs(3 * 60), seeding: Duration::from_secs(30 * 60) }
    }
}

/// What makes a download a torrent.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TorrentRecord {
    pub info_hash: String,
    /// The content of its `.torrent` file is saved. Missing for new magnet links.
    pub has_content: bool,
    /// All files if missing.
    pub selected: Option<Vec<u32>>,
    /// It has more than a single file, as far as that is known.
    pub is_folder: bool,
    /// The name in the download folder belongs to it.
    pub is_claimed: bool,
    pub is_complete: bool,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub uploaded: u64,
}

/// What only a running torrent has.
pub(super) struct LiveTorrent {
    traffic: Arc<TorrentTraffic>,
    running: OnceLock<Arc<dyn RunningTorrent>>,
    measured_sent: AtomicU64,
}

/// Lists of files that somebody has looked at, so that nothing is fetched twice.
pub(super) struct Preview {
    info_hash: String,
    /// Where it came from, unless it was a magnet link.
    url: Option<String>,
    content: Arc<[u8]>,
    peers: Vec<SocketAddr>,
    since: Instant,
}

/// The engine's part for torrents.
pub(super) struct Torrents {
    pub client: Option<Arc<dyn TorrentClient>>,
    pub settings: watch::Sender<TorrentSettings>,
    pub upload_limiter: Arc<crate::limiter::Limiter>,
    pub patience: TorrentPatience,
    pub cache: std::path::PathBuf,
    pub lists: super::trackers::Lists,
}

impl Torrents {
    pub fn follow(&self, settings: &Settings) {
        self.upload_limiter.set_rate(settings.upload_limit);
        let new = TorrentSettings { port: settings.torrent_port, upnp: settings.torrent_upnp };
        self.settings.send_if_modified(|current| std::mem::replace(current, new) != new);
    }
}

impl Engine {
    /// What a torrent holds, without adding it. For a magnet link this asks other users and may take
    /// a while; dropping the future ends that.
    pub async fn inspect_torrent(
        &self,
        url: Option<String>,
        torrent: Option<String>,
    ) -> Result<TorrentPreview> {
        let client = self.inner.torrent_client()?.clone();
        let content = match (torrent, url) {
            (Some(torrent), _) => decode(&torrent)?.into(),
            (None, Some(url)) if is_magnet(&url) => self.content_of_magnet(&client, &url).await?,
            (None, Some(url)) => {
                let url = crate::links::parse(&url)?;
                let known = self.inner.lock().preview(|preview| preview.url.as_ref() == Some(&url));
                match known {
                    Some((content, _)) => content,
                    None => {
                        let response = self.verify(&AddRequest::new(&url), &url, &[]).await?.0;
                        let content: Arc<[u8]> = self.inner.read_torrent(response).await?.into();
                        let facts = client.read(&content).map_err(Error::Rejected)?;
                        self.inner.lock().remember(facts.info_hash, Some(url), content.clone(), Vec::new());
                        content
                    }
                }
            }
            (None, None) => return Err(Error::Invalid("there is neither a link nor a torrent file".into())),
        };
        let facts = client.read(&content).map_err(Error::Invalid)?;
        Ok(TorrentPreview {
            name: facts.name,
            info_hash: facts.info_hash,
            total: facts.files.iter().map(|file| file.size).sum(),
            files: facts.files,
        })
    }

    async fn content_of_magnet(&self, client: &Arc<dyn TorrentClient>, link: &str) -> Result<Arc<[u8]>> {
        let facts = client.read_magnet(link).map_err(Error::Invalid)?;
        let known = {
            let mut state = self.inner.lock();
            if let Some((content, _)) = state.preview(|preview| preview.info_hash == facts.info_hash) {
                return Ok(content);
            }
            state.find_torrent(&facts.info_hash)
        };
        if let Some(id) = known
            && let Some(content) = self.inner.load(id, Attachment::Content).await?
        {
            return Ok(content.into());
        }
        // Spawned because it needs a Tokio context, and ends together with this future. So does
        // `timeout` itself, which must not be called before.
        let search = client.resolve(link, self.inner.torrent_network());
        let search = async { timeout(INSPECT_TIMEOUT, search).await };
        let mut search = Ending(self.inner.runtime.spawn(search));
        let found = (&mut search.0).await.map_err(|_| Error::Rejected("internal error".into()))?;
        let found = found.map_err(|_| Error::Rejected(NOBODY.into()))?;
        self.inner.lock().remember(facts.info_hash, None, found.content.clone(), found.peers);
        Ok(found.content)
    }

    /// `None` if the request is not about a torrent.
    pub(super) async fn add_if_torrent(&self, request: &AddRequest) -> Option<Result<(DownloadInfo, bool)>> {
        let source = if let Some(torrent) = &request.torrent {
            match decode(torrent) {
                Ok(content) => Source::Content(content.into(), Vec::new()),
                Err(error) => return Some(Err(error)),
            }
        } else if is_magnet(&request.url) {
            Source::Magnet
        } else {
            let url = crate::links::parse(&request.url).ok()?;
            let (content, peers) = self.inner.lock().preview(|preview| preview.url.as_ref() == Some(&url))?;
            Source::Content(content, peers)
        };
        Some(self.add_torrent(request, source).await)
    }

    /// The answer to a verified add turned out to be a torrent.
    pub(super) async fn add_fetched_torrent(
        &self,
        request: &AddRequest,
        response: Response,
    ) -> Result<(DownloadInfo, bool)> {
        let content = self.inner.read_torrent(response).await?.into();
        self.add_torrent(request, Source::Content(content, Vec::new())).await.map_err(|error| match error {
            Error::Invalid(message) => Error::Rejected(message),
            other => other,
        })
    }

    async fn add_torrent(&self, request: &AddRequest, source: Source) -> Result<(DownloadInfo, bool)> {
        let client = self.inner.torrent_client()?.clone();
        if request.directory.as_deref().is_some_and(|directory| !directory.is_absolute()) {
            return Err(Error::Invalid("the download folder must be an absolute path".into()));
        }
        let (info_hash, name, proposed, content, peers) = match source {
            Source::Content(content, peers) => {
                let facts = client.read(&content).map_err(Error::Invalid)?;
                (facts.info_hash.clone(), Some(facts.name.clone()), None, Some((content, facts)), peers)
            }
            Source::Magnet => {
                let magnet = client.read_magnet(&request.url).map_err(Error::Invalid)?;
                let known = self.inner.lock().preview(|preview| preview.info_hash == magnet.info_hash);
                let (content, peers) = match known {
                    Some((content, peers)) => {
                        let facts = client.read(&content).map_err(Error::Invalid)?;
                        (Some((content, facts)), peers)
                    }
                    None => (None, Vec::new()),
                };
                let name = content.as_ref().map(|(_, facts)| facts.name.clone()).or(magnet.name);
                (magnet.info_hash, name, magnet.files, content, peers)
            }
        };
        let selected = match (&request.files, proposed) {
            (Some(files), _) => Some(checked_selection(files, content.as_ref().map(|(_, facts)| facts))?),
            // A link may be older than the torrent, so its wish only counts if it makes sense.
            (None, Some(files)) => checked_selection(&files, content.as_ref().map(|(_, facts)| facts)).ok(),
            (None, None) => None,
        };
        let _adding = loop {
            let adding = self.inner.adding.lock().await;
            let existing = self.inner.lock().find_torrent(&info_hash);
            let Some(id) = existing else { break adding };
            if request.if_known == IfKnown::Refuse {
                return Err(Error::Known(id));
            }
            // That one may have to wait for its drive, which is no reason to keep others from adding.
            drop(adding);
            match self.add_again(id, request).await {
                // Somebody was removing it.
                Err(Error::NotFound(_)) => {}
                result => return result.map(|info| (info, false)),
            }
        };
        let suggestion = request.filename.as_deref().and_then(filename::sanitize);
        // That of the torrent file says nothing about what is in there.
        let suggestion = suggestion.filter(|name| !is_torrent_name(name));
        let facts = content.as_ref().map(|(_, facts)| facts);
        let torrent = TorrentRecord {
            has_content: facts.is_some(),
            is_folder: facts.is_some_and(|facts| !facts.is_file),
            total: facts.map(|facts| selected_size(facts, selected.as_deref())),
            info_hash: info_hash.clone(),
            selected,
            ..TorrentRecord::default()
        };
        let filename = suggestion.clone().or_else(|| name.as_deref().and_then(filename::sanitize));
        let filename = filename.unwrap_or_else(|| info_hash.clone());
        let (id, plan, directory) = {
            let mut state = self.inner.lock();
            if state.shutting_down {
                return Err(Error::WrongState("the engine is shutting down"));
            }
            let (plan, directory) = state.plan(request, &filename, torrent.is_folder)?;
            state.next_id += 1;
            (state.next_id - 1, plan, directory)
        };
        if let Some((content, _)) = &content {
            self.inner.attach(id, Attachment::Content, content.to_vec()).await?;
        }
        {
            let mut state = self.inner.lock();
            let record = Record {
                filename_fixed: suggestion.is_some(),
                filename,
                // With the content at hand, nobody asks there again.
                url: links::without_password(request.url.trim()),
                directory,
                speed_limit: request.speed_limit,
                state: if request.start_paused { DownloadState::Paused } else { DownloadState::Queued },
                priority: request.priority,
                torrent: Some(torrent),
                plan,
                ..Record::new(id, state.take_queue_position())
            };
            let mut entry = Entry::new(record, None, &state.plans.outlook);
            entry.peers = peers;
            self.inner.send(EngineEvent::Added(entry.info()));
            state.downloads.insert(id, entry);
            self.inner.start_queued(&mut state);
        }
        let _ = self.inner.save(id).await;
        Ok((self.get(id)?, true))
    }

    /// Points to what is there already. Starts it again if it had been given up.
    async fn add_again(&self, id: DownloadId, request: &AddRequest) -> Result<DownloadInfo> {
        let _turn = self.inner.turn(id).await?;
        let info = self.get(id)?;
        let was_given_up = matches!(info.state, DownloadState::Failed | DownloadState::Cancelled);
        if was_given_up && !request.start_paused {
            self.inner.enqueue(&[id]).await;
        }
        self.get(id)
    }

    /// Changes which files of a torrent are fetched, before or while that happens.
    pub async fn select_files(&self, id: DownloadId, files: Vec<u32>) -> Result<DownloadInfo> {
        let client = self.inner.torrent_client()?.clone();
        let _turn = self.inner.turn(id).await?;
        if self.inner.lock().entry(id)?.record.torrent.is_none() {
            return Err(Error::WrongState("only torrents have files to choose from"));
        }
        let Some(place) = self.inner.torrent_place(id).await? else {
            return Err(Error::WrongState("the files of this torrent are not known yet"));
        };
        let facts = client.read(&place.content).map_err(Error::Invalid)?;
        let selected = checked_selection(&files, Some(&facts))?;
        let needs_more = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            let Some(torrent) = &mut entry.record.torrent else { return self.get(id) };
            let has = |file: &u32| is_selected(torrent.selected.as_deref(), *file);
            let needs_more = torrent.is_complete && !selected.iter().all(has);
            torrent.selected = Some(selected.clone());
            torrent.is_complete &= !needs_more;
            entry.insight = None;
            if let Some(running) = entry.running().filter(|_| !needs_more) {
                running.select(selected.clone());
            }
            needs_more
        };
        if needs_more {
            // It has to wait for a place again.
            self.inner.stop(&[id], DownloadState::Queued).await;
        }
        let place = TorrentPlace { selected: Some(selected), ..place };
        let downloaded = selected_part(&facts, &place, &client.describe(&place));
        {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            if entry.live.is_none()
                && let Some(torrent) = &mut entry.record.torrent
            {
                torrent.total = Some(selected_size(&facts, place.selected.as_deref()));
                torrent.downloaded = downloaded;
                if needs_more {
                    entry.record.state = DownloadState::Queued;
                    entry.record.finished_at = None;
                }
            }
            self.inner.send(EngineEvent::Updated(entry.info()));
            self.inner.start_queued(&mut state);
        }
        let _ = self.inner.save(id).await;
        self.get(id)
    }

    /// `None` if it is not a torrent.
    pub(super) fn torrent_details(&self, id: DownloadId) -> Result<Option<DownloadDetails>> {
        let mut state = self.inner.lock();
        let entry = state.entry(id)?;
        let Some(torrent) = entry.record.torrent.clone() else { return Ok(None) };
        if torrent.has_content && entry.facts.is_none() {
            drop(state);
            // Read once, and only for those that somebody looks at.
            let facts = self.inner.load_facts(id);
            state = self.inner.lock();
            state.entry(id)?.facts = facts;
        }
        let needs_insight = {
            let entry = state.entry(id)?;
            entry.running().is_none() && entry.insight.is_none() && torrent.has_content
        };
        if needs_insight {
            drop(state);
            let insight = self.inner.describe(id);
            state = self.inner.lock();
            state.entry(id)?.insight = insight;
        }
        let entry = state.entry(id)?;
        let insight = match entry.running() {
            Some(running) => running.insight(),
            None => entry.insight.clone().unwrap_or_default(),
        };
        let facts = entry.facts.clone().unwrap_or_default();
        let files = facts.files.iter().zip(insight.downloaded.iter().copied().chain(std::iter::repeat(0)));
        let info = entry.info();
        let record = &entry.record;
        let average = info.downloaded.checked_div(record.active_seconds);
        Ok(Some(DownloadDetails {
            id,
            map: insight.map,
            speed_history: entry.history.samples(),
            upload_history: entry.upload_history.samples(),
            // Whole seconds make it look faster than it was.
            average_speed: average.map_or(info.speed, |speed| speed.min(record.peak_speed)),
            peak_speed: record.peak_speed,
            active_seconds: record.active_seconds,
            torrent: Some(TorrentDetails {
                info_hash: torrent.info_hash.clone(),
                files: files
                    .map(|(file, downloaded)| {
                        let mut file = file.clone();
                        file.selected = is_selected(torrent.selected.as_deref(), file.index);
                        file.downloaded = downloaded;
                        file
                    })
                    .collect(),
                peers: insight.peers,
                known_peers: insight.known_peers,
                trackers: facts.trackers.iter().map(|tracker| without_secrets(tracker)).collect(),
                piece_length: facts.piece_length,
                pieces: facts.pieces,
                is_private: facts.is_private,
            }),
            ..DownloadDetails::default()
        }))
    }
}

enum Source {
    Content(Arc<[u8]>, Vec<SocketAddr>),
    Magnet,
}

/// Ends the task when nobody waits for it any more.
pub(super) struct Ending<T>(pub JoinHandle<T>);

impl<T> Drop for Ending<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl State {
    fn find_torrent(&self, info_hash: &str) -> Option<DownloadId> {
        let is_it = |entry: &&Entry| {
            entry.record.torrent.as_ref().is_some_and(|torrent| torrent.info_hash == info_hash)
        };
        self.downloads.values().find(is_it).map(|entry| entry.record.id)
    }

    fn preview(&mut self, is_it: impl Fn(&Preview) -> bool) -> Option<(Arc<[u8]>, Vec<SocketAddr>)> {
        self.previews.retain(|preview| preview.since.elapsed() < PREVIEW_LIFE);
        let preview = self.previews.iter().find(|preview| is_it(preview))?;
        Some((preview.content.clone(), preview.peers.clone()))
    }

    fn remember(
        &mut self,
        info_hash: String,
        url: Option<String>,
        content: Arc<[u8]>,
        peers: Vec<SocketAddr>,
    ) {
        self.previews.retain(|preview| preview.info_hash != info_hash || preview.url != url);
        if self.previews.len() >= MAX_PREVIEWS {
            self.previews.remove(0);
        }
        self.previews.push(Preview { info_hash, url, content, peers, since: Instant::now() });
    }
}

impl Entry {
    fn running(&self) -> Option<&Arc<dyn RunningTorrent>> {
        self.live.as_ref()?.torrent.as_ref()?.running.get()
    }

    /// Without what [`super::planning::Outlook`] adds.
    pub(super) fn torrent_info(&self, torrent: &TorrentRecord) -> DownloadInfo {
        let record = &self.record;
        let numbers = self.running().map(|running| running.numbers());
        let live = self.live.as_ref();
        let traffic = live.and_then(|live| live.torrent.as_ref()).map(|torrent| &torrent.traffic);
        let speed = live.map_or(0, |live| live.shared.speed.load(Ordering::Relaxed));
        let upload_speed = traffic.map_or(0, |traffic| traffic.upload_speed.load(Ordering::Relaxed));
        let uploaded = torrent.uploaded + traffic.map_or(0, |traffic| traffic.sent());
        let (downloaded, total) = match &numbers {
            Some(numbers) => (numbers.downloaded, Some(numbers.total)),
            None => (torrent.downloaded, torrent.total),
        };
        let is_loading = record.state == DownloadState::Downloading && speed > 0;
        let eta_seconds =
            total.filter(|_| is_loading).map(|total| total.saturating_sub(downloaded).div_ceil(speed));
        let (state, total, downloaded, note) = match self.copy_progress() {
            Some((copied, total)) => (DownloadState::Processing, Some(total), copied, Some(super::MOVING)),
            None => (record.state, total, downloaded, None),
        };
        let text = display_text(&TextInput {
            state,
            total,
            downloaded,
            speed,
            eta_seconds,
            error: record.error.as_deref(),
            uploaded,
            upload_speed,
            note,
        });
        DownloadInfo {
            id: record.id,
            url: record.url.clone(),
            filename: record.filename.clone(),
            directory: record.directory.clone(),
            state,
            total,
            downloaded,
            speed,
            eta_seconds,
            connections: numbers.as_ref().map_or(0, |numbers| numbers.peers),
            resumable: Some(true),
            speed_limit: record.speed_limit,
            error: record.error.clone(),
            created_at: record.created_at,
            finished_at: record.finished_at,
            kind: Kind::Torrent,
            priority: record.priority,
            sources: numbers.as_ref().map_or(0, |numbers| numbers.sources),
            uploaded,
            upload_speed,
            verified: torrent.is_complete,
            category: None,
            start_at: None,
            page: None,
            needs_new_link: false,
            awaits_link: false,
            is_page: false,
            unpacked: None,
            text,
        }
    }

    /// With the numbers of a torrent up to now, which otherwise come at the end of a run.
    pub(super) fn record_to_save(&self) -> Record {
        let mut record = self.record.clone();
        let live = self.live.as_ref().and_then(|live| live.torrent.as_ref());
        if let (Some(torrent), Some(live)) = (&mut record.torrent, live) {
            torrent.uploaded += live.traffic.sent();
            if let Some(numbers) = live.running.get().map(|running| running.numbers()) {
                (torrent.downloaded, torrent.total) = (numbers.downloaded, Some(numbers.total));
            }
        }
        record
    }

    /// Returns what was sent since the last time.
    pub(super) fn measure_upload(&mut self, now: Instant, time: Duration) -> u64 {
        let Some(torrent) = self.live.as_ref().and_then(|live| live.torrent.as_ref()) else { return 0 };
        let sent = torrent.traffic.sent();
        let new = sent - torrent.measured_sent.swap(sent, Ordering::Relaxed);
        self.upload_history.push(now, super::insight::per_second(new, time));
        new
    }

    /// Nobody sends anything at the moment, so there is no point in reserving speed for it.
    pub(super) fn is_waiting_for_peers(&self) -> bool {
        self.running().is_some_and(|running| running.numbers().sources == 0)
    }
}

impl Inner {
    /// So that a crash does not make a torrent give everything once more.
    pub(super) async fn save_torrents(self: &Arc<Self>) {
        let running: Vec<DownloadId> = {
            let state = self.lock();
            let running = state.downloads.values().filter(|entry| entry.running().is_some());
            running.map(|entry| entry.record.id).collect()
        };
        let _ = self.save_all(&running).await;
    }

    fn torrent_client(&self) -> Result<&Arc<dyn TorrentClient>> {
        self.torrents.client.as_ref().ok_or_else(|| Error::Invalid(UNSUPPORTED.into()))
    }

    fn torrent_network(&self) -> TorrentNetwork {
        TorrentNetwork {
            transport: self.transport.clone(),
            settings: self.torrents.settings.subscribe(),
            trackers: self.torrents.lists.subscribe(),
            cache: self.torrents.cache.clone(),
        }
    }

    /// Whether the answer is a torrent rather than the file that somebody wants.
    pub(super) fn is_torrent(&self, response: &Response) -> bool {
        self.torrents.client.is_some() && is_torrent(response)
    }

    async fn read_torrent(&self, response: Response) -> Result<Vec<u8>> {
        // The caller may be outside of Tokio, which `timeout` does not survive.
        let reading = async { timeout(FETCH_TIMEOUT, response.read_all(MAX_CONTENT)).await };
        let content =
            self.runtime.spawn(reading).await.map_err(|_| Error::Rejected("internal error".into()))?;
        let content = content.map_err(|_| Error::Rejected("the server does not respond".into()))?;
        content.map_err(|error| Error::Rejected(error.message))
    }

    async fn attach(self: &Arc<Self>, id: DownloadId, kind: Attachment, content: Vec<u8>) -> Result<()> {
        let inner = self.clone();
        run_blocking(&self.runtime, move || inner.attach_now(id, kind, &content)).await
    }

    fn attach_now(&self, id: DownloadId, kind: Attachment, content: &[u8]) -> io::Result<()> {
        let _lane = self.lane(id);
        self.store.read().unwrap().attach(id, kind, content)
    }

    async fn load(self: &Arc<Self>, id: DownloadId, kind: Attachment) -> Result<Option<Vec<u8>>> {
        let inner = self.clone();
        run_blocking(&self.runtime, move || Ok(inner.store.read().unwrap().attachment(id, kind))).await
    }

    pub(super) fn load_facts(&self, id: DownloadId) -> Option<Arc<TorrentFacts>> {
        let content = self.store.read().unwrap().attachment(id, Attachment::Content)?;
        self.torrents.client.as_ref()?.read(&content).ok().map(Arc::new)
    }

    fn describe(&self, id: DownloadId) -> Option<TorrentInsight> {
        let place = self.torrent_place_now(id)?;
        Some(self.torrents.client.as_ref()?.describe(&place))
    }

    /// `None` as long as the content is unknown.
    async fn torrent_place(self: &Arc<Self>, id: DownloadId) -> Result<Option<TorrentPlace>> {
        let inner = self.clone();
        run_blocking(&self.runtime, move || Ok(inner.torrent_place_now(id))).await
    }

    fn torrent_place_now(&self, id: DownloadId) -> Option<TorrentPlace> {
        let (directory, name, selected) = {
            let state = self.lock();
            let record = &state.downloads.get(&id)?.record;
            (record.directory.clone(), record.filename.clone(), record.torrent.as_ref()?.selected.clone())
        };
        let store = self.store.read().unwrap();
        Some(TorrentPlace {
            content: store.attachment(id, Attachment::Content)?.into(),
            directory,
            name,
            selected,
            resume: store.attachment(id, Attachment::Resume),
        })
    }

    /// The files that go with these downloads. Call before their entries and states disappear.
    pub(super) async fn torrent_places(self: &Arc<Self>, ids: &[DownloadId]) -> Vec<TorrentPlace> {
        let claimed: Vec<DownloadId> = {
            let state = self.lock();
            let has_files = |id: &&DownloadId| {
                let torrent = state.downloads.get(id).and_then(|entry| entry.record.torrent.as_ref());
                torrent.is_some_and(|torrent| torrent.is_claimed)
            };
            ids.iter().filter(has_files).copied().collect()
        };
        let mut places = Vec::new();
        for id in claimed {
            places.extend(self.torrent_place(id).await.ok().flatten());
        }
        places
    }

    pub(super) async fn delete_torrents(&self, places: Vec<TorrentPlace>, finished: bool) -> Result<()> {
        let Some(client) = self.torrents.client.clone().filter(|_| !places.is_empty()) else { return Ok(()) };
        run_blocking(&self.runtime, move || {
            places.iter().try_for_each(|place| client.delete(place, finished))
        })
        .await
    }

    /// After its files are gone.
    pub(super) async fn forget_resume(self: &Arc<Self>, id: DownloadId) {
        let inner = self.clone();
        let forget = move || {
            let _lane = inner.lane(id);
            inner.store.read().unwrap().detach(id, Attachment::Resume);
        };
        let _ = self.runtime.spawn_blocking(forget).await;
    }

    /// Replaces a download whose server has sent a `.torrent` file by what that file stands for.
    pub(super) async fn turn_into_torrent(
        self: &Arc<Self>,
        id: DownloadId,
        response: Response,
    ) -> Result<()> {
        let client = self.torrent_client()?.clone();
        let content = self.read_torrent(response).await?;
        let facts = client.read(&content).map_err(Error::Rejected)?;
        if self.lock().find_torrent(&facts.info_hash).is_some() {
            return Err(Error::Rejected("this torrent is in the list already".into()));
        }
        self.attach(id, Attachment::Content, content).await?;
        let mut state = self.lock();
        let record = &mut state.entry(id)?.record;
        record.forget_secrets();
        let suggestion =
            Some(record.filename.clone()).filter(|name| record.filename_fixed && !is_torrent_name(name));
        record.filename_fixed = suggestion.is_some();
        record.filename =
            suggestion.or_else(|| filename::sanitize(&facts.name)).unwrap_or_else(|| facts.info_hash.clone());
        record.torrent = Some(TorrentRecord {
            has_content: true,
            is_folder: !facts.is_file,
            total: Some(selected_size(&facts, None)),
            info_hash: facts.info_hash,
            ..TorrentRecord::default()
        });
        Ok(())
    }

    pub(super) fn start_torrent(self: &Arc<Self>, entry: &mut Entry) {
        let id = entry.record.id;
        let Some(torrent) = &entry.record.torrent else { return };
        let is_seeding = torrent.is_complete;
        let shared = Arc::new(Shared::new(&[], &[], Sources::none(), entry.record.speed_limit));
        let traffic =
            TorrentTraffic::new(shared.clone(), self.limiter.clone(), self.torrents.upload_limiter.clone());
        let live = Arc::new(LiveTorrent {
            traffic: Arc::new(traffic),
            running: OnceLock::new(),
            measured_sent: AtomicU64::new(0),
        });
        let (stop, stopped) = watch::channel(false);
        let (running, ended) = watch::channel(());
        entry.live = Some(Live {
            torrent: Some(live.clone()),
            ..Live::new(shared, stop, ended, entry.record.active_seconds)
        });
        entry.insight = None;
        if !is_seeding {
            entry.record.state = DownloadState::Connecting;
            entry.record.finished_at = None;
        }
        entry.record.error = None;
        self.send(EngineEvent::Updated(entry.info()));

        let inner = self.clone();
        self.runtime.spawn(async move {
            let _ = inner.save(id).await;
            let outcome = inner.run_torrent(id, live, stopped, is_seeding).await;
            inner.torrent_ended(id, outcome).await;
            drop(running);
        });
    }

    async fn run_torrent(
        self: &Arc<Self>,
        id: DownloadId,
        live: Arc<LiveTorrent>,
        mut stop: watch::Receiver<bool>,
        is_seeding: bool,
    ) -> Result<TorrentOutcome> {
        let client = self.torrent_client()?.clone();
        let mut watcher = Watcher::new(self.clone(), id, live.clone());
        if self.torrent_place(id).await?.is_none() {
            let link = self.lock().entry(id)?.record.url.clone();
            if !is_magnet(&link) {
                return Err(Error::WrongState(CONTENT_GONE));
            }
            let search = self.find_content(id, &client, link);
            tokio::select! {
                () = stopped(&mut stop) => return Ok(TorrentOutcome::Stopped),
                found = search => found?,
                failure = watcher.watch() => return Ok(TorrentOutcome::Failed(failure)),
            }
        }
        self.claim_name(id, &client).await?;
        let place = self.torrent_place(id).await?;
        let place = place.ok_or(Error::WrongState(CONTENT_GONE))?;
        let chosen = place.selected.clone();
        let (uploaded, peers) = {
            let mut state = self.lock();
            let entry = state.entry(id)?;
            let uploaded = entry.record.torrent.as_ref().map_or(0, |torrent| torrent.uploaded);
            (uploaded, std::mem::take(&mut entry.peers))
        };
        let host = Arc::new(Host { inner: self.clone(), id });
        let (running, run) = client.start(TorrentJob {
            place,
            peers,
            only_seed: is_seeding,
            uploaded,
            host,
            traffic: live.traffic.clone(),
            network: self.torrent_network(),
            stop: stop.clone(),
        });
        let _ = live.running.set(running.clone());
        {
            // Whoever has chosen other files since `place` was read has not reached it yet.
            let mut state = self.lock();
            let torrent = state.entry(id)?.record.torrent.as_ref();
            if let Some(selected) = torrent.and_then(|torrent| torrent.selected.clone())
                && chosen.as_ref() != Some(&selected)
            {
                running.select(selected);
            }
        }
        let mut run = std::pin::pin!(run);
        tokio::select! {
            outcome = &mut run => Ok(outcome),
            failure = watcher.watch() => {
                // The state has to be saved all the same.
                self.lock().stop_live(id);
                run.await;
                Ok(TorrentOutcome::Failed(failure))
            }
        }
    }

    /// Asks other users what a magnet link stands for.
    async fn find_content(
        self: &Arc<Self>,
        id: DownloadId,
        client: &Arc<dyn TorrentClient>,
        link: String,
    ) -> Result<()> {
        let found = client.resolve(&link, self.torrent_network()).await;
        let facts = client.read(&found.content).map_err(Error::Rejected)?;
        self.attach(id, Attachment::Content, found.content.to_vec()).await?;
        {
            let mut state = self.lock();
            let entry = state.entry(id)?;
            entry.peers = found.peers;
            if !entry.record.filename_fixed
                && let Some(name) = filename::sanitize(&facts.name)
            {
                entry.record.filename = name;
            }
            if let Some(torrent) = &mut entry.record.torrent {
                // Chosen before anybody could know the files.
                torrent.selected =
                    torrent.selected.take().and_then(|files| checked_selection(&files, Some(&facts)).ok());
                torrent.total = Some(selected_size(&facts, torrent.selected.as_deref()));
                (torrent.has_content, torrent.is_folder) = (true, !facts.is_file);
            }
            self.send(EngineEvent::Updated(entry.info()));
        }
        let _ = self.save(id).await;
        Ok(())
    }

    /// Reserves a file or folder that nobody else has. As for other downloads, the state knows about
    /// it before it exists.
    async fn claim_name(self: &Arc<Self>, id: DownloadId, client: &Arc<dyn TorrentClient>) -> Result<()> {
        let is_claimed = |torrent: &TorrentRecord| torrent.is_claimed;
        if self.lock().entry(id)?.record.torrent.as_ref().is_some_and(is_claimed) {
            return Ok(());
        }
        let Some(content) = self.load(id, Attachment::Content).await? else { return Ok(()) };
        let is_file = client.read(&content).map_err(Error::Invalid)?.is_file;
        let (directory, wanted) = {
            let mut state = self.lock();
            let record = &mut state.entry(id)?.record;
            if let Some(torrent) = &mut record.torrent {
                torrent.is_folder = !is_file;
            }
            let wanted = record.filename.clone();
            (state.settle_directory(id, &wanted)?, wanted)
        };
        for number in 0..=MAX_NUMBER {
            let name = match (is_file, number) {
                (true, _) => filename::numbered(&wanted, number),
                (false, 0) => wanted.clone(),
                // What looks like an extension belongs to the name of a folder.
                (false, _) => format!("{wanted} ({number})"),
            };
            let part = disk::part_name(&name);
            let (target, partial) = (directory.join(&name), directory.join(&part));
            let folder = directory.clone();
            let is_free = run_blocking(&self.runtime, move || {
                fs::create_dir_all(folder)?;
                Ok([target, partial].iter().all(|path| path.symlink_metadata().is_err()))
            });
            if !is_free.await? {
                continue;
            }
            {
                let mut state = self.lock();
                if state.is_claimed(id, &directory, &part) {
                    continue;
                }
                let record = &mut state.entry(id)?.record;
                record.filename = name.clone();
                record.part = Some(part.clone());
                if let Some(torrent) = &mut record.torrent {
                    torrent.is_claimed = true;
                }
            }
            let _ = self.save(id).await;
            let path = directory.join(if is_file { &part } else { &name });
            let created = run_blocking(&self.runtime, move || match is_file {
                true => disk::create(&path).map(drop),
                false => fs::create_dir(&path),
            });
            match created.await {
                Ok(()) => return Ok(()),
                // Somebody else was quicker.
                Err(Error::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists => {
                    if let Some(torrent) = &mut self.lock().entry(id)?.record.torrent {
                        torrent.is_claimed = false;
                    }
                }
                Err(error) => {
                    let mut state = self.lock();
                    let record = &mut state.entry(id)?.record;
                    record.part = None;
                    if let Some(torrent) = &mut record.torrent {
                        torrent.is_claimed = false;
                    }
                    return Err(error);
                }
            }
        }
        Err(Error::Io(io::Error::other("there are too many files with this name")))
    }

    async fn torrent_ended(self: &Arc<Self>, id: DownloadId, outcome: Result<TorrentOutcome>) {
        let _ending = self.ending.read().await;
        let ratio = self.lock().settings.seed_ratio;
        {
            let mut state = self.lock();
            let now_at = Instant::now();
            let (received, sent) = state.entry(id).map_or((0, 0), |entry| entry.measure_both(now_at));
            state.received_since += received;
            state.sent_since += sent;
            if let Some(entry) = state.downloads.get_mut(&id) {
                let numbers = entry.running().map(|running| running.numbers());
                let live = entry.live.take();
                let sent = live
                    .as_ref()
                    .and_then(|live| live.torrent.as_ref())
                    .map_or(0, |live| live.traffic.sent());
                let then = live.as_ref().map_or(DownloadState::Paused, |live| live.then);
                let record = &mut entry.record;
                let Some(torrent) = &mut record.torrent else { return };
                torrent.uploaded += sent;
                if let Some(numbers) = numbers.filter(|numbers| numbers.total > 0) {
                    (torrent.downloaded, torrent.total) = (numbers.downloaded, Some(numbers.total));
                }
                (record.error, record.starts) = (None, 0);
                let will_go_on =
                    then == DownloadState::Queued && matches!(outcome, Ok(TorrentOutcome::Stopped));
                record.state = match outcome {
                    _ if torrent.is_complete && will_go_on && !torrent.has_given_enough(ratio) => {
                        DownloadState::Seeding
                    }
                    _ if torrent.is_complete => DownloadState::Completed,
                    Ok(TorrentOutcome::Stopped) => then,
                    Ok(TorrentOutcome::Failed(message)) => {
                        (record.error, record.finished_at) = (Some(message), Some(now()));
                        DownloadState::Failed
                    }
                    Err(error) => {
                        let message = match error {
                            Error::Io(error) => crate::worker::disk_error(&error),
                            other => other.to_string(),
                        };
                        (record.error, record.finished_at) = (Some(message), Some(now()));
                        DownloadState::Failed
                    }
                };
                self.send(EngineEvent::Updated(entry.info()));
            }
            self.start_queued(&mut state);
        }
        let _ = self.save(id).await;
    }
}

impl TorrentRecord {
    /// `ratio` in percent of its size.
    fn has_given_enough(&self, ratio: u32) -> bool {
        u128::from(self.uploaded) * 100 >= u128::from(self.total.unwrap_or(0)) * u128::from(ratio)
    }
}

/// Reports the progress of a running torrent, and decides when enough is enough.
struct Watcher {
    inner: Arc<Inner>,
    id: DownloadId,
    live: Arc<LiveTorrent>,
    speed: SpeedMeter,
    upload_speed: SpeedMeter,
    received: u64,
    received_at: Instant,
    sent: u64,
    sent_at: Instant,
    reported: Option<DownloadInfo>,
}

impl Watcher {
    fn new(inner: Arc<Inner>, id: DownloadId, live: Arc<LiveTorrent>) -> Self {
        let now = Instant::now();
        Self {
            inner,
            id,
            live,
            speed: SpeedMeter::new(0),
            upload_speed: SpeedMeter::new(0),
            received: 0,
            received_at: now,
            sent: 0,
            sent_at: now,
            reported: None,
        }
    }

    /// Only ends if nobody has sent anything for too long. Returns why.
    async fn watch(&mut self) -> String {
        let mut ticks = interval(PROGRESS_INTERVAL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last = Instant::now();
        loop {
            ticks.tick().await;
            let inner = self.inner.clone();
            let mut state = inner.lock();
            let settings = state.settings.clone();
            let is_outranked = state.is_outranked(self.id);
            let Ok(entry) = state.entry(self.id) else { continue };
            let is_seeding = entry.record.state == DownloadState::Seeding;
            if is_seeding && last.elapsed() < SEEDING_INTERVAL {
                continue;
            }
            last = Instant::now();
            let traffic = &self.live.traffic;
            let (received, sent) = (traffic.received(), traffic.sent());
            traffic.shared.speed.store(self.speed.update(received), Ordering::Relaxed);
            traffic.upload_speed.store(self.upload_speed.update(sent), Ordering::Relaxed);
            if received != self.received {
                (self.received, self.received_at) = (received, last);
                (entry.dry_spells, entry.has_yielded) = (0, false);
                if entry.record.state == DownloadState::Retrying {
                    (entry.record.state, entry.record.error) = (DownloadState::Downloading, None);
                }
            }
            if entry.record.state == DownloadState::Checking {
                // Nobody is asked for anything as long as that takes.
                self.received_at = last;
            }
            if sent != self.sent || !is_seeding {
                (self.sent, self.sent_at) = (sent, last);
            }
            if let Some(running) = entry.running() {
                running.limit_sources(if is_outranked { OUTRANKED_SOURCES } else { u32::MAX });
            }
            if is_seeding {
                let torrent = entry.record.torrent.clone().unwrap_or_default();
                let torrent = TorrentRecord { uploaded: torrent.uploaded + sent, ..torrent };
                let is_boring = last - self.sent_at > inner.torrents.patience.seeding;
                if is_boring || torrent.has_given_enough(settings.seed_ratio) {
                    entry.stop();
                }
            } else if last - self.received_at > inner.torrents.patience.download {
                self.received_at = last;
                entry.dry_spells += 1;
                let numbers = entry.running().map(|running| running.numbers()).unwrap_or_default();
                let reason = match (numbers.peers, numbers.problem) {
                    (0, Some(problem)) => format!("{NOBODY} ({problem})"),
                    (0, None) => NOBODY.to_owned(),
                    _ => NOT_READY.to_owned(),
                };
                if entry.dry_spells > settings.max_retries {
                    return reason;
                }
                (entry.record.state, entry.record.error) = (DownloadState::Retrying, Some(reason));
                inner.send(EngineEvent::Updated(entry.info()));
                state.let_others_go_first(self.id);
                continue;
            }
            let info = entry.info();
            if self.reported.as_ref() != Some(&info) {
                inner.send(EngineEvent::Updated(info.clone()));
                self.reported = Some(info);
            }
        }
    }
}

impl State {
    /// Whether something more important is being loaded.
    pub(super) fn is_outranked(&self, id: DownloadId) -> bool {
        let Some(entry) = self.downloads.get(&id) else { return false };
        self.downloads.values().any(|other| {
            other.record.priority > entry.record.priority && other.record.state == DownloadState::Downloading
        })
    }

    /// A torrent that nobody sends must not keep a place that others could use.
    fn let_others_go_first(&mut self, id: DownloadId) {
        let is_waiting = |entry: &Entry| {
            entry.record.state == DownloadState::Queued
                && entry.live.is_none()
                && !self.has_to_wait(&entry.record)
        };
        let active = self.downloads.values().filter(|entry| entry.record.state.is_active()).count();
        if active < self.settings.max_concurrent as usize || !self.downloads.values().any(is_waiting) {
            return;
        }
        let queue_position = self.take_queue_position();
        if let Some(entry) = self.downloads.get_mut(&id)
            && let Some(live) = &mut entry.live
        {
            entry.record.queue_position = queue_position;
            entry.has_yielded = true;
            if !live.is_ending() {
                live.then = DownloadState::Queued;
            }
            let _ = live.stop.send(true);
        }
    }

    fn stop_live(&mut self, id: DownloadId) {
        if let Some(entry) = self.downloads.get(&id) {
            entry.stop();
        }
    }
}

impl Entry {
    fn stop(&self) {
        if let Some(live) = &self.live {
            let _ = live.stop.send(true);
        }
    }
}

struct Host {
    inner: Arc<Inner>,
    id: DownloadId,
}

impl Host {
    fn unpack_if_wanted(&self, state: &mut State) {
        let is_wanted = state.downloads.get(&self.id).is_some_and(|entry| state.is_to_unpack(&entry.record));
        if let Some(entry) = state.downloads.get_mut(&self.id).filter(|_| is_wanted) {
            self.inner.start_unpacking(entry, false);
        }
    }
}

impl TorrentHost for Host {
    fn enter(&self, phase: TorrentPhase) {
        let mut state = self.inner.lock();
        let ratio = state.settings.seed_ratio;
        let Ok(entry) = state.entry(self.id) else { return };
        let is_retrying = entry.record.state == DownloadState::Retrying;
        let Some(torrent) = &mut entry.record.torrent else { return };
        match phase {
            // Sending goes on with what is right.
            TorrentPhase::Checking if torrent.is_complete => return,
            TorrentPhase::Checking => entry.record.state = DownloadState::Checking,
            // It is still the same attempt until data arrives.
            TorrentPhase::Connecting | TorrentPhase::Downloading if is_retrying || torrent.is_complete => {
                return;
            }
            TorrentPhase::Connecting => entry.record.state = DownloadState::Connecting,
            TorrentPhase::Downloading => entry.record.state = DownloadState::Downloading,
            TorrentPhase::Complete => {
                let is_new = !std::mem::replace(&mut torrent.is_complete, true);
                let has_given_enough = torrent.has_given_enough(ratio);
                entry.record.error = None;
                entry.record.verified = true;
                if is_new {
                    entry.record.finished_at = Some(now());
                }
                if has_given_enough {
                    // Becomes completed as soon as it has stopped.
                    entry.stop();
                } else {
                    entry.record.state = DownloadState::Seeding;
                }
                if is_new {
                    // To others it is sent in the same hours as any other.
                    entry.record.plan.ignores_hours = false;
                    state.statistics.count(now(), 0, 0, 1);
                    self.unpack_if_wanted(&mut state);
                }
            }
        }
        let Ok(entry) = state.entry(self.id) else { return };
        self.inner.send(EngineEvent::Updated(entry.info()));
        self.inner.start_queued(&mut state);
        drop(state);
        if phase == TorrentPhase::Complete {
            let (inner, id) = (self.inner.clone(), self.id);
            self.inner.runtime.spawn(async move { inner.save(id).await });
        }
    }

    fn save(&self, resume: Vec<u8>) -> io::Result<()> {
        self.inner.attach_now(self.id, Attachment::Resume, &resume)
    }

    fn rename(&self, name: &str) -> io::Result<()> {
        let _lane = self.inner.lane(self.id);
        let record = {
            let mut state = self.inner.lock();
            let entry = state.entry(self.id).map_err(io::Error::other)?;
            entry.record.filename = name.to_owned();
            entry.record_to_save()
        };
        self.inner.store.read().unwrap().save_download(record)
    }
}

fn is_magnet(url: &str) -> bool {
    url.trim_start().get(..7).is_some_and(|scheme| scheme.eq_ignore_ascii_case("magnet:"))
}

fn is_torrent_name(name: &str) -> bool {
    name.len() > 8 && name.get(name.len() - 8..).is_some_and(|end| end.eq_ignore_ascii_case(".torrent"))
}

fn is_torrent(response: &Response) -> bool {
    let kind =
        response.header("content-type").and_then(|kind| kind.split(';').next()).unwrap_or_default().trim();
    let is_page = kind.eq_ignore_ascii_case("text/html");
    matches!(response.status, 200 | 203 | 206)
        && (kind.eq_ignore_ascii_case("application/x-bittorrent")
            || (!is_page && is_torrent_name(&suggested_name(response))))
}

/// Trackers of private communities put a key of the user into the address.
fn without_secrets(tracker: &str) -> String {
    let Ok(url) = Url::parse(tracker) else { return String::new() };
    let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
    format!("{}://{}{port}", url.scheme(), url.host_str().unwrap_or_default())
}

/// The selection comes from `checked_selection`, so it is sorted. Torrents can have 200,000 files.
fn is_selected(selected: Option<&[u32]>, index: u32) -> bool {
    selected.is_none_or(|files| files.binary_search(&index).is_ok())
}

fn checked_selection(files: &[u32], facts: Option<&TorrentFacts>) -> Result<Vec<u32>> {
    let chosen: BTreeSet<u32> = files.iter().copied().collect();
    if chosen.is_empty() {
        return Err(Error::Invalid("choose at least one file".into()));
    }
    if let Some(facts) = facts {
        let known: BTreeSet<u32> = facts.files.iter().map(|file| file.index).collect();
        if let Some(unknown) = chosen.difference(&known).next() {
            return Err(Error::Invalid(format!("this torrent has no file {unknown}")));
        }
    }
    Ok(chosen.into_iter().collect())
}

fn selected_size(facts: &TorrentFacts, selected: Option<&[u32]>) -> u64 {
    facts.files.iter().filter(|file| is_selected(selected, file.index)).map(|file| file.size).sum()
}

fn selected_part(facts: &TorrentFacts, place: &TorrentPlace, insight: &TorrentInsight) -> u64 {
    let files = facts.files.iter().zip(&insight.downloaded);
    files
        .filter(|(file, _)| is_selected(place.selected.as_deref(), file.index))
        .map(|(_, downloaded)| downloaded)
        .sum()
}

/// Base64, with or without line breaks and padding.
fn decode(text: &str) -> Result<Vec<u8>> {
    let invalid = || Error::Invalid("the torrent file is not valid Base64".into());
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut buffer, mut bits) = (0u32, 0);
    for character in
        text.trim_end_matches(['=', '\n', '\r', ' ']).bytes().filter(|byte| !byte.is_ascii_whitespace())
    {
        let digit = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return Err(invalid()),
        };
        buffer = buffer << 6 | u32::from(digit);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    if bytes.is_empty() || bytes.len() > MAX_CONTENT {
        return Err(invalid());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_in_all_forms() {
        for text in ["aGVsbG8gdG9ycmVudA==", "aGVsbG8gdG9ycmVudA", "aGVs\r\nbG8gdG9y\ncmVudA==\n"] {
            assert_eq!(decode(text).unwrap(), b"hello torrent");
        }
        assert_eq!(decode("_-8=").unwrap(), [0xff, 0xef]);
        for text in ["", "=", "ä", "a b!"] {
            assert!(decode(text).is_err(), "{text}");
        }
    }

    #[test]
    fn torrents_are_recognised() {
        assert!(is_magnet(" MAGNET:?xt=x") && !is_magnet("http://a/magnet:") && !is_magnet("ä"));
        assert!(
            is_torrent_name("a.Torrent") && !is_torrent_name(".torrent") && !is_torrent_name("äätorrent")
        );
        assert_eq!(without_secrets("https://t.example:8/abc123/announce?key=x"), "https://t.example:8");
    }

    #[test]
    fn enough_is_measured_by_the_size() {
        let torrent = TorrentRecord { total: Some(1000), uploaded: 1500, ..TorrentRecord::default() };
        assert!(
            torrent.has_given_enough(150) && !torrent.has_given_enough(151) && torrent.has_given_enough(0)
        );
    }
}
