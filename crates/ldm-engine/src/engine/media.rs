//! Videos in the list and the queue. Reading pages and fetching is up to a [`MediaClient`].

mod pace;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{fs, io};

use ldm_types::format::{TextInput, display_text};
use ldm_types::{
    AddRequest, Cookie, DownloadDetails, DownloadId, DownloadInfo, DownloadState, EngineEvent, Kind,
    MediaDetails, MediaFormat, MediaPreview, MediaRequest, MediaTools,
};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep};
use url::Url;

use super::torrents::Ending;
use super::{Engine, Entry, Handle, Inner, Live, MOVING, State, now};
use crate::error::Error;
use crate::links;
use crate::media::{
    MediaClient, MediaContext, MediaError, MediaErrorKind, MediaFacts, MediaHost, MediaJob, MediaOutcome,
    MediaPhase, MediaProgress,
};
use crate::net::{base64, is_public};
use crate::sources::Sources;
use crate::store::Record;
use crate::transfer::{Outcome, SpeedMeter};
use crate::worker::{Fault, Shared, blocking, disk_error, stopped};
use crate::{Result, disk, filename};
use pace::Pace;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);
const SAVE_INTERVAL: Duration = Duration::from_secs(5);
const SETTLING: Duration = Duration::from_secs(8);
const MAX_THUMBNAIL: usize = 512 * 1024;
const MAX_THUMBNAIL_ATTEMPTS: usize = 4;
const MAX_SUBTITLES: usize = 20;
const MAX_NUMBER: u32 = 9999;
const READING: &str = "Reading the page";
const NO_FILE: &str = "yt-dlp has left no file behind";

/// What makes a download a video. Holds cookies until it is finished.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct MediaRecord {
    pub request: MediaRequest,
    pub needs_cookies: bool,
    pub details: MediaDetails,
    pub is_live: bool,
    /// Which formats the data in the folder is of.
    pub formats: Option<String>,
    pub downloaded: u64,
    pub total: Option<u64>,
}

impl MediaRecord {
    /// A new attempt reports the picture again before it comes to the sound, where it was already.
    fn is_further_than(&self, progress: &MediaProgress) -> bool {
        let fraction = |downloaded: u64, total: Option<u64>| {
            total.filter(|total| *total > 0).map(|total| downloaded as f64 / total as f64)
        };
        match (fraction(self.downloaded, self.total), fraction(progress.downloaded, progress.total)) {
            (Some(own), Some(new)) => own > new,
            (Some(_), None) => true,
            (None, _) => self.total.is_none() && self.downloaded > progress.downloaded,
        }
    }

    pub fn forget_progress(&mut self) {
        (self.formats, self.total, self.downloaded, self.is_live) = (None, None, 0, false);
    }
}

/// What only a running one has.
#[derive(Default)]
pub(super) struct LiveMedia(Mutex<Numbers>);

#[derive(Clone, Default)]
struct Numbers {
    progress: MediaProgress,
    /// Of the attempts before this one.
    received_before: u64,
    note: Option<&'static str>,
    /// Since it began to load, or got another limit. Until some time after that, its speed says nothing.
    paced_at: Option<Instant>,
}

impl Engine {
    /// What a page offers. `cookies` are used only if the site refuses without them. Dropping the
    /// future ends the search.
    pub async fn inspect_media(&self, url: &str, cookies: Vec<Cookie>) -> Result<MediaPreview> {
        let client = self.inner.media.clone().ok_or(Error::NeedsTools)?;
        let url = web_address(url)?;
        let inner = self.inner.clone();
        // Spawned because the caller may be outside of Tokio.
        let search = async move {
            let found = client.inspect(url.clone(), cookies, inner.media_context()).await?;
            let mut preview = found.preview;
            preview.thumbnail = inner.thumbnail(&url, found.thumbnails).await;
            Ok(preview)
        };
        let mut search = Ending(self.inner.runtime.spawn(search));
        (&mut search.0).await.map_err(|_| Error::Rejected("internal error".into()))?.map_err(for_user)
    }

    pub async fn media_tools(&self) -> MediaTools {
        let Some(client) = &self.inner.media else { return MediaTools::default() };
        let tools = client.tools(self.inner.media_context());
        self.inner.runtime.spawn(tools).await.unwrap_or_default()
    }

    /// Returns at once; [`Self::media_tools`] tells how far it is.
    pub async fn install_media_tools(&self) -> Result<MediaTools> {
        let client = self.inner.media.as_ref().ok_or(Error::NeedsTools)?;
        let install = client.install(self.inner.media_context());
        self.inner.runtime.spawn(install).await.map_err(io::Error::other)?.map_err(for_user)?;
        Ok(self.media_tools().await)
    }

    /// Deletes what [`Self::install_media_tools`] has fetched, or ends it.
    pub async fn remove_media_tools(&self) -> Result<MediaTools> {
        let client = self.inner.media.as_ref().ok_or(Error::NeedsTools)?;
        let remove = client.remove(self.inner.media_context());
        self.inner.runtime.spawn(remove).await.map_err(io::Error::other)?.map_err(for_user)?;
        Ok(self.media_tools().await)
    }

    pub(super) async fn add_media(
        &self,
        request: &AddRequest,
        url: &str,
        media: &MediaRequest,
    ) -> Result<DownloadInfo> {
        let url = web_address(url)?;
        if request.directory.as_deref().is_some_and(|directory| !directory.is_absolute()) {
            return Err(Error::Invalid("the download folder must be an absolute path".into()));
        }
        if !self.media_tools().await.is_ready {
            return Err(Error::NeedsTools);
        }
        let suggestion = request.filename.as_deref().and_then(filename::sanitize);
        let mut media = media.clone();
        media.max_height = media.max_height.filter(|&height| height > 0);
        media.subtitles.retain(|language| is_language(language));
        media.subtitles.truncate(MAX_SUBTITLES);
        let id = {
            let mut state = self.inner.lock();
            if state.shutting_down {
                return Err(Error::WrongState("the engine is shutting down"));
            }
            let (plan, directory) = state.plan(request, likely_name(media.format), false)?;
            let id = state.next_id;
            state.next_id += 1;
            let record = Record {
                filename_fixed: suggestion.is_some(),
                filename: suggestion.unwrap_or_else(|| provisional_name(&url)),
                url,
                directory,
                plan,
                connections: request
                    .connections
                    .map(|count| count.clamp(1, ldm_types::Settings::MAX_CONNECTIONS)),
                speed_limit: request.speed_limit,
                state: if request.start_paused { DownloadState::Paused } else { DownloadState::Queued },
                priority: request.priority,
                media: Some(MediaRecord { request: media, ..MediaRecord::default() }),
                ..Record::new(id, state.take_queue_position())
            };
            let entry = Entry::new(record, None, &state.plans.outlook);
            self.inner.send(EngineEvent::Added(entry.info()));
            state.downloads.insert(id, entry);
            self.inner.start_queued(&mut state);
            id
        };
        let _ = self.inner.save(id).await;
        self.get(id)
    }

    /// `None` if it is not a video.
    pub(super) fn media_details(&self, id: DownloadId) -> Result<Option<DownloadDetails>> {
        let mut state = self.inner.lock();
        let entry = state.entry(id)?;
        let Some(media) = &entry.record.media else { return Ok(None) };
        let (info, record) = (entry.info(), &entry.record);
        let average = info.downloaded.checked_div(record.active_seconds);
        Ok(Some(DownloadDetails {
            id,
            speed_history: entry.history.samples(),
            // Whole seconds make it look faster than it was.
            average_speed: average.map_or(info.speed, |speed| speed.min(record.peak_speed)),
            peak_speed: record.peak_speed,
            active_seconds: record.active_seconds,
            media: Some(media.details.clone()),
            ..DownloadDetails::default()
        }))
    }
}

impl Entry {
    fn media_numbers(&self) -> Option<Numbers> {
        Some(self.live.as_ref()?.media.as_ref()?.0.lock().unwrap().clone())
    }

    pub(super) fn media_info(&self, media: &MediaRecord) -> DownloadInfo {
        let record = &self.record;
        let numbers = self.media_numbers().unwrap_or_default();
        let speed = match &self.live {
            Some(live) if record.state == DownloadState::Downloading => {
                live.shared.speed.load(Ordering::Relaxed)
            }
            _ => 0,
        };
        let (downloaded, total) = (media.downloaded, media.total);
        let eta_seconds =
            total.filter(|_| speed > 0).map(|total| total.saturating_sub(downloaded).div_ceil(speed));
        let is_loading = record.state == DownloadState::Downloading;
        let (state, total, downloaded, note) = match self.copy_progress() {
            Some((copied, total)) => (DownloadState::Processing, Some(total), copied, Some(MOVING)),
            None => (record.state, total, downloaded, numbers.note),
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
            directory: record.directory.clone(),
            state,
            total,
            downloaded,
            speed,
            eta_seconds,
            connections: if is_loading { numbers.progress.connections } else { 0 },
            resumable: media.formats.as_ref().map(|_| !media.is_live),
            speed_limit: record.speed_limit,
            error: record.error.clone(),
            created_at: record.created_at,
            finished_at: record.finished_at,
            kind: Kind::Media,
            priority: record.priority,
            sources: u32::from(is_loading),
            text,
            ..DownloadInfo::default()
        }
    }

    /// It needs no speed now, or could not use it.
    pub(super) fn is_processing_media(&self) -> bool {
        self.record.media.is_some() && self.record.state == DownloadState::Processing
    }

    /// It takes what it may, as far as anybody can tell so far.
    pub(super) fn is_settling_media(&self) -> bool {
        self.media_numbers().is_some_and(|numbers| {
            self.record.state != DownloadState::Retrying
                && numbers.paced_at.is_none_or(|since| since.elapsed() < SETTLING)
        })
    }

    /// Loses nothing when it stops. A live stream would.
    pub(super) fn can_stop_media(&self, media: &MediaRecord) -> bool {
        self.record.state == DownloadState::Downloading && !media.is_live
    }
}

impl Inner {
    fn media_context(&self) -> MediaContext {
        let settings = self.lock().settings.clone();
        MediaContext {
            transport: self.transport.clone(),
            proxy: settings.proxy,
            state: self.state_dir.clone(),
            updates: settings.media.update_tools,
        }
    }

    /// In Base64. The addresses come from the page, so they must not lead into the user's network,
    /// unless the page is there itself.
    async fn thumbnail(&self, page: &str, addresses: Vec<String>) -> Option<String> {
        let fetcher = self.fetcher(!is_local(page));
        for address in addresses.iter().take(MAX_THUMBNAIL_ATTEMPTS) {
            let Ok(address) = web_address(address) else { continue };
            if let Ok(answer) = fetcher.fetch(&address, &[], MAX_THUMBNAIL).await
                && answer.status == 200
                && is_picture(&answer.body)
            {
                return Some(base64(&answer.body));
            }
        }
        None
    }

    pub(super) fn start_media(self: &Arc<Self>, entry: &mut Entry) {
        let id = entry.record.id;
        let shared = Arc::new(Shared::new(&[], &[], Sources::none(), entry.record.speed_limit));
        let media = Arc::new(LiveMedia::default());
        let (stop, stopped) = watch::channel(false);
        let (running, ended) = watch::channel(());
        entry.live = Some(Live {
            media: Some(media.clone()),
            ..Live::new(shared.clone(), stop, ended, entry.record.active_seconds)
        });
        entry.record.state = DownloadState::Connecting;
        entry.record.error = None;
        entry.record.finished_at = None;
        self.send(EngineEvent::Updated(entry.info()));

        let inner = self.clone();
        self.runtime.spawn(async move {
            let _ = inner.save(id).await;
            let handle = Handle { inner: inner.clone(), id };
            let run = Run { handle: handle.clone(), shared, media, stop: stopped };
            let outcome = run.run().await;
            handle.forget_empty_folder().await;
            inner.ended(id, outcome).await;
            drop(running);
        });
    }
}

impl State {
    /// What a running video may take now: its own limit, and what the limit for all, and its part of it are.
    fn pace_of(&self, id: DownloadId, common: u64) -> (u64, u64, u64) {
        let live = self.downloads.get(&id).and_then(|entry| entry.live.as_ref());
        live.map_or((0, 0, 0), |live| (live.shared.limiter.rate(), common, live.shared.share.rate()))
    }
}

/// One video from the queue to its file, with all attempts.
struct Run {
    handle: Handle,
    shared: Arc<Shared>,
    media: Arc<LiveMedia>,
    stop: watch::Receiver<bool>,
}

impl Run {
    async fn run(mut self) -> Outcome {
        let mut failures = 0;
        loop {
            let before = self.shared.received.load(Ordering::Relaxed);
            let error = match self.attempt().await {
                Ok(Some(file)) => match self.finish(file).await {
                    Ok(()) => return Outcome::Completed,
                    Err(message) => return Outcome::Failed(message),
                },
                Ok(None) => return Outcome::Stopped,
                Err(Fault::Stopped) => return Outcome::Stopped,
                Err(Fault::Local(message)) => return Outcome::Failed(message),
                Err(Fault::Net { error, .. }) => error,
                Err(_) => return Outcome::Failed("internal error".to_owned()),
            };
            self.shared.speed.store(0, Ordering::Relaxed);
            if !error.transient {
                return Outcome::Failed(error.message);
            }
            if self.shared.received.load(Ordering::Relaxed) > before {
                failures = 0;
            }
            failures += 1;
            if failures > self.handle.settings().max_retries {
                return Outcome::Failed(error.message);
            }
            let delay = self.handle.inner.timing.backoff(failures);
            self.handle.set_state(DownloadState::Retrying, Some(error.message));
            let _ = self.handle.save().await;
            tokio::select! {
                () = stopped(&mut self.stop) => return Outcome::Stopped,
                () = sleep(delay) => {}
            }
        }
    }

    /// The file that yt-dlp has made, or `None` if it was stopped.
    async fn attempt(&mut self) -> Result<Option<PathBuf>, Fault> {
        let client = self.handle.inner.media.clone();
        let client: Arc<dyn MediaClient> =
            client.ok_or_else(|| Fault::Local(Error::NeedsTools.to_string()))?;
        let folder = self.open_folder().await?;
        let (url, media) = self.handle.record(|record| (record.url.clone(), record.media.clone()));
        let media = media.unwrap_or_default();
        let (rate, limits) = {
            let state = self.handle.inner.lock();
            // Nobody has given it a share yet.
            state.share_speed();
            let limits = state.pace_of(self.handle.id, self.handle.inner.limiter.rate());
            (Pace::wanted(limits), limits)
        };
        let (rate, speed_limit) = watch::channel(rate);
        {
            let mut numbers = self.media.0.lock().unwrap();
            numbers.received_before = self.shared.received.load(Ordering::Relaxed);
            numbers.progress = MediaProgress::default();
            numbers.paced_at = None;
        }
        let host = Arc::new(Host {
            handle: self.handle.clone(),
            shared: self.shared.clone(),
            media: self.media.clone(),
        });
        let job = MediaJob {
            url,
            needs_cookies: media.needs_cookies,
            was_live: media.is_live && media.downloaded > 0,
            formats: media.formats,
            request: media.request,
            folder: folder.clone(),
            connections: self.handle.connections(),
            speed_limit,
            host,
            context: self.handle.inner.media_context(),
            stop: self.stop.clone(),
        };
        let mut fetching = client.fetch(job);
        let outcome = tokio::select! {
            outcome = &mut fetching => outcome,
            never = self.watch(rate, Pace::new(limits)) => match never {},
        };
        match outcome {
            MediaOutcome::Complete(file) if file.parent() == Some(&folder) => Ok(Some(file)),
            MediaOutcome::Complete(_) => Err(Fault::Local(NO_FILE.to_owned())),
            MediaOutcome::Stopped => Ok(None),
            MediaOutcome::Failed(error) => Err(self.fault(error, &folder).await),
        }
    }

    /// Reports the progress, and passes on limits that have changed.
    async fn watch(&self, rate: watch::Sender<u64>, mut pace: Pace) -> std::convert::Infallible {
        let mut ticks = interval(PROGRESS_INTERVAL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut speed = SpeedMeter::new(self.shared.received.load(Ordering::Relaxed));
        let mut saved = Instant::now();
        let mut reported = None;
        loop {
            ticks.tick().await;
            let received = self.shared.received.load(Ordering::Relaxed);
            self.shared.speed.store(speed.update(received), Ordering::Relaxed);
            let info = {
                let mut state = self.handle.inner.lock();
                let limits = state.pace_of(self.handle.id, self.handle.inner.limiter.rate());
                if let Some(changed) = pace.follow(limits, self.shared.speed.load(Ordering::Relaxed)) {
                    self.media.0.lock().unwrap().paced_at = Some(Instant::now());
                    rate.send_replace(changed);
                }
                state.entry(self.handle.id).ok().map(|entry| entry.info())
            };
            if info != reported {
                self.handle.emit();
                reported = info;
            }
            if saved.elapsed() >= SAVE_INTERVAL {
                saved = Instant::now();
                let _ = self.handle.save().await;
            }
        }
    }

    async fn fault(&self, error: MediaError, folder: &Path) -> Fault {
        let is_transient = match error.kind {
            MediaErrorKind::Transient => true,
            // ffmpeg does not always say why.
            MediaErrorKind::Processing => {
                let needed = self.handle.record(|record| record.media.as_ref().and_then(|media| media.total));
                let folder = folder.to_owned();
                let free = blocking(move || disk::free_space(&folder)).await.ok();
                if free.is_some_and(|free| free < needed.unwrap_or(0).max(1_000_000)) {
                    return Fault::Local(disk_error(&io::ErrorKind::StorageFull.into()));
                }
                false
            }
            _ => false,
        };
        let error = crate::transport::TransportError {
            message: error.message,
            transient: is_transient,
            retry_after: None,
        };
        error.into()
    }

    /// The hidden folder next to the file to be. As for other downloads, the state knows about it
    /// before it exists.
    async fn open_folder(&self) -> Result<PathBuf, Fault> {
        let (directory, part, has_data) = self.handle.record(|record| {
            let has_data = record.media.as_ref().is_some_and(|media| media.downloaded > 0);
            (record.directory.clone(), record.part.clone(), has_data)
        });
        if let Some(part) = part {
            let folder = directory.join(part);
            let (path, parent) = (folder.clone(), directory.clone());
            let exists = blocking(move || {
                // Most likely on a drive that is not plugged in right now.
                if has_data && !parent.is_dir() {
                    return Err(io::ErrorKind::NotConnected.into());
                }
                Ok(path.symlink_metadata().is_ok_and(|entry| entry.is_dir()))
            });
            if exists.await? {
                return Ok(folder);
            }
            self.handle.record(|record| {
                record.part = None;
                record.media.iter_mut().for_each(MediaRecord::forget_progress);
            });
        }
        let id = self.handle.id;
        let format = self.handle.record(|record| record.media.as_ref().map(|media| media.request.format));
        // That of its category, which has to be known before anything is written.
        let directory = self.handle.settle_directory(likely_name(format.unwrap_or_default()));
        for number in 0..=MAX_NUMBER {
            let name = filename::numbered(&format!(".video-{id}.part"), number);
            let folder = directory.join(&name);
            let (path, parent) = (folder.clone(), directory.clone());
            let is_free = blocking(move || {
                fs::create_dir_all(parent)?;
                Ok(path.symlink_metadata().is_err())
            });
            if !is_free.await? {
                continue;
            }
            self.handle.record(|record| record.part = Some(name));
            let _ = self.handle.save().await;
            let path = folder.clone();
            let created = blocking(move || match disk::create_hidden_folder(&path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                created => created.map(|()| true),
            });
            match created.await {
                Ok(true) => return Ok(folder),
                // Somebody else was quicker.
                Ok(false) => self.handle.record(|record| record.part = None),
                Err(fault) => {
                    self.handle.record(|record| record.part = None);
                    return Err(fault);
                }
            }
        }
        Err(Fault::Local("there are too many files with this name".to_owned()))
    }

    /// Gives the file the name of the video, next to others with the same one.
    async fn finish(&self, file: PathBuf) -> Result<(), String> {
        let extension = file.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
        let (directory, wanted, url) = self.handle.record(|record| {
            let wanted = final_name(record, extension);
            (record.directory.clone(), wanted, record.url.clone())
        });
        let named = self.name(&file, &directory, &wanted, &url).await;
        self.handle.record(|record| record.finalizing = false);
        named.map_err(|fault| match fault {
            Fault::Local(message) => message,
            _ => NO_FILE.to_owned(),
        })
    }

    async fn name(&self, file: &Path, directory: &Path, wanted: &str, url: &str) -> Result<(), Fault> {
        let (path, url) = (file.to_owned(), url.to_owned());
        let length = blocking(move || {
            // Not a link to something that is none of our business.
            if !path.symlink_metadata()?.is_file() {
                return Err(io::Error::other(NO_FILE));
            }
            let opened = disk::open_part(&path)?;
            disk::complete(&opened, &path, &url, None)?;
            Ok(opened.metadata()?.len())
        });
        let length = length.await?;
        let mut number = 0;
        loop {
            let (folder, name) = (directory.to_owned(), wanted.to_owned());
            number = blocking(move || disk::free_number(&folder, &name, number)).await?;
            let name = filename::numbered(wanted, number);
            number += 1;
            // Saved before renaming, so that `recover` finds the file after a crash.
            self.handle.record(|record| {
                record.finalizing = true;
                record.filename = name.clone();
                if let Some(media) = &mut record.media {
                    (media.downloaded, media.total) = (length, Some(length));
                }
            });
            let _ = self.handle.save().await;
            let (from, target) = (file.to_owned(), directory.join(name));
            let renamed = blocking(move || match disk::rename_new(&from, &target) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                renamed => renamed.and_then(|()| disk::sync_parent(&target)).map(|()| true),
            });
            if renamed.await? {
                break;
            }
        }
        if let Some(folder) =
            self.handle.record(|record| record.part.take().map(|part| record.directory.join(part)))
        {
            // What is left in there is of no use, and no reason to fail.
            let _ = blocking(move || fs::remove_dir_all(folder)).await;
        }
        Ok(())
    }
}

impl Handle {
    /// Nothing has arrived, so there is nothing to go on from.
    async fn forget_empty_folder(&self) {
        let folder = self.record(|record| record.part.as_ref().map(|part| record.directory.join(part)));
        // Fails if there is anything in it.
        if let Some(folder) = folder
            && blocking(move || fs::remove_dir(folder)).await.is_ok()
        {
            self.record(|record| record.part = None);
        }
    }
}

struct Host {
    handle: Handle,
    shared: Arc<Shared>,
    media: Arc<LiveMedia>,
}

impl MediaHost for Host {
    fn enter(&self, phase: MediaPhase) {
        let (state, note) = match phase {
            MediaPhase::Reading => (DownloadState::Connecting, Some(READING)),
            MediaPhase::Downloading => (DownloadState::Downloading, None),
            MediaPhase::Processing(note) => (DownloadState::Processing, Some(note)),
        };
        {
            let mut numbers = self.media.0.lock().unwrap();
            numbers.note = note;
            if phase == MediaPhase::Downloading {
                numbers.paced_at = Some(Instant::now());
            }
        }
        self.handle.set_state(state, None);
    }

    fn found(&self, facts: MediaFacts) {
        self.handle.record(|record| {
            let Some(media) = &mut record.media else { return };
            if media.formats.as_ref().is_some_and(|formats| *formats != facts.formats) {
                media.forget_progress();
            }
            media.formats = Some(facts.formats);
            media.is_live = facts.is_live;
            media.details = MediaDetails {
                title: facts.title,
                author: facts.author,
                site: facts.site,
                duration: facts.duration,
                quality: facts.quality,
            };
            record.filename = final_name(record, &facts.extension);
        });
        self.handle.emit();
        let handle = self.handle.clone();
        self.handle.inner.runtime.spawn(async move { handle.save_if_known().await });
    }

    fn needs_cookies(&self) {
        self.handle.record(|record| {
            record.media.iter_mut().for_each(|media| media.needs_cookies = true);
        });
    }

    fn progress(&self, progress: MediaProgress) {
        let received = {
            let mut numbers = self.media.0.lock().unwrap();
            numbers.progress = progress;
            numbers.received_before + progress.received
        };
        self.shared.received.fetch_max(received, Ordering::Relaxed);
        self.handle.record(|record| {
            if let Some(media) = &mut record.media
                && !media.is_further_than(&progress)
            {
                (media.downloaded, media.total) = (progress.downloaded, progress.total);
            }
        });
    }

    fn keeps_recording(&self) -> bool {
        let state = self.handle.inner.lock();
        let live = state.downloads.get(&self.handle.id).and_then(|entry| entry.live.as_ref());
        live.is_some_and(|live| live.then != DownloadState::Cancelled)
    }
}

/// After a crash in the last moment: the file may have its name already.
pub(super) fn recover(record: &mut Record) {
    let Some(media) = &record.media else { return };
    let target = record.directory.join(&record.filename);
    let has_file = |folder: &Path| {
        let extension = Path::new(&record.filename).extension().unwrap_or_default();
        folder.join("media").with_extension(extension).exists()
    };
    let folder = record.part.as_ref().map(|part| record.directory.join(part));
    let is_moved = !folder.as_deref().is_some_and(has_file);
    if is_moved && fs::metadata(target).is_ok_and(|file| file.len() == media.downloaded) {
        record.state = DownloadState::Completed;
        record.finished_at = Some(now());
        record.part = None;
        record.forget_secrets();
        if let Some(folder) = folder {
            let _ = fs::remove_dir_all(folder);
        }
    }
}

/// From the title of the video, or what the user wants instead, with the ending of what it became.
fn final_name(record: &Record, extension: &str) -> String {
    let is_plain =
        (1..=8).contains(&extension.len()) && extension.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let extension = if is_plain { extension } else { "mkv" };
    let title = record.media.as_ref().map(|media| media.details.title.as_str()).unwrap_or_default();
    let stem = match record.filename_fixed {
        true => without_media_extension(&record.filename).to_owned(),
        // Slashes belong to the title here, and are no path.
        false => title.replace(['/', '\\'], "_").replace(char::is_control, " "),
    };
    let stem = stem.trim().trim_end_matches(['.', ' ']);
    let stem = if stem.is_empty() { "video" } else { stem };
    filename::sanitize(&format!("{stem}.{extension}")).unwrap_or_else(|| format!("video.{extension}"))
}

fn without_media_extension(name: &str) -> &str {
    const KNOWN: [&str; 14] =
        ["mp4", "mkv", "webm", "mov", "m4v", "flv", "avi", "ts", "mp3", "m4a", "opus", "ogg", "aac", "wav"];
    match name.rsplit_once('.') {
        Some((stem, end)) if KNOWN.contains(&end.to_ascii_lowercase().as_str()) => stem,
        _ => name,
    }
}

/// Of the same kind as what it will be, for its category.
pub(crate) fn likely_name(format: MediaFormat) -> &'static str {
    if format.has_picture() { "video.mp4" } else { "sound.mp3" }
}

fn web_address(text: &str) -> Result<String> {
    let url = links::parse(text)?;
    match url.starts_with("http") {
        true => Ok(url),
        false => Err(Error::Invalid("only http and https links can be pages with videos".into())),
    }
}

/// Until the title is known.
fn provisional_name(url: &str) -> String {
    let host = Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
    let name = format!("Video from {}", host.trim_start_matches("www."));
    filename::sanitize(&name).unwrap_or_else(|| "video".to_owned())
}

/// Such as `en`, `pt-BR` or `zh-Hans`. yt-dlp takes more than that for a pattern.
fn is_language(text: &str) -> bool {
    (1..=35).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// The page is on this computer or in its network, as far as the address tells.
fn is_local(url: &str) -> bool {
    match Url::parse(url).ok().as_ref().and_then(Url::host) {
        Some(url::Host::Ipv4(address)) => !is_public(address.into()),
        Some(url::Host::Ipv6(address)) => !is_public(address.into()),
        Some(url::Host::Domain(name)) => {
            !name.contains('.') || name.ends_with(".local") || name.ends_with(".localhost")
        }
        None => false,
    }
}

fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

fn for_user(error: MediaError) -> Error {
    match error.kind {
        MediaErrorKind::NeedsTools => Error::NeedsTools,
        MediaErrorKind::NoMedia => Error::NoMedia(error.message),
        MediaErrorKind::NeedsLogin => Error::NeedsLogin(error.message),
        _ => Error::Rejected(error.message),
    }
}
