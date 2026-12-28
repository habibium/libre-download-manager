//! When downloads run, where they go, and what happens after them.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use ldm_types::format::{TextInput, display_text};
use ldm_types::{
    AddRequest, Category, DownloadId, DownloadInfo, DownloadState, EngineEvent, EngineStatus, QueueMove,
    Settings, TimeWindow, WhenDone,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::time::sleep;

use super::unpacking::Attempt;
use super::{Engine, Entry, Inner, State};
use crate::clock::{Clock, in_words, open_until, opens_at};
use crate::error::Error;
use crate::store::Record;
use crate::{Result, filename};

/// More than that is a mistake, such as milliseconds.
const MAX_AHEAD: u64 = 10 * 366 * 86_400;
/// If the computer slept through the moment, it must not turn itself off in front of the user.
const TOO_LATE: u64 = 10;

#[derive(Debug, Clone)]
pub struct PlanTiming {
    /// How often the clock is looked at while something depends on it. Timers stand still while a
    /// computer sleeps, and know nothing of clocks that are set.
    pub check: Duration,
    /// From the end of the last download to [`WhenDone`].
    pub countdown: Duration,
}

impl Default for PlanTiming {
    fn default() -> Self {
        Self { check: Duration::from_secs(20), countdown: Duration::from_secs(60) }
    }
}

/// What the user wants with a download, saved with its record.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Plan {
    pub start_at: Option<u64>,
    /// Resumed by hand outside of the download hours. Holds until they begin.
    pub ignores_hours: bool,
    /// From the request. Otherwise, the name decides.
    pub category: Option<String>,
    /// Above the folder of the category, which is settled together with the name of the file. Missing if
    /// the user has chosen the folder.
    pub base: Option<PathBuf>,
    /// Below the folder of the category.
    pub folder: Option<String>,
    pub unpack: Option<bool>,
    pub unpacking: Option<Attempt>,
    pub unpacked: Option<PathBuf>,
    /// Why there is nothing unpacked.
    pub unpack_error: Option<String>,
    /// The archive was deleted after unpacking. Whatever has its name now is something else.
    pub is_file_gone: bool,
}

impl Plan {
    /// Folders in here, for a state that moves together with them.
    pub fn places(&mut self) -> impl Iterator<Item = &mut PathBuf> {
        self.base.iter_mut().chain(&mut self.unpacked)
    }
}

/// What the texts and categories of all downloads depend on.
#[derive(Debug)]
pub(super) struct Outlook {
    pub clock: Arc<dyn Clock>,
    view: Mutex<View>,
}

#[derive(Debug, Default)]
struct View {
    categories: Vec<Category>,
    hours: TimeWindow,
    waits_until: Option<u64>,
}

impl Outlook {
    pub fn new(clock: Arc<dyn Clock>) -> Arc<Self> {
        Arc::new(Self { clock, view: Mutex::default() })
    }

    /// Why a queued download does not start, if that is planned.
    pub fn note(&self, record: &Record) -> Option<String> {
        if record.state != DownloadState::Queued {
            return None;
        }
        let now = self.clock.now();
        let view = self.view.lock().unwrap();
        if let Some(at) = record.plan.start_at.filter(|at| *at > now) {
            let opens = view.hours.is_on.then(|| opens_at(&view.hours, &*self.clock, at)).flatten();
            return Some(match in_words(&*self.clock, now, opens.unwrap_or(at)) {
                (Some(day), time) => format!("Starts on {day} at {time}"),
                (None, time) => format!("Starts at {time}"),
            });
        }
        let until = view.waits_until.filter(|_| !record.plan.ignores_hours)?;
        Some(match in_words(&*self.clock, now, until) {
            (Some(day), time) => format!("Waits until {day} at {time}"),
            (None, time) => format!("Waits until {time}"),
        })
    }

    fn category(&self, record: &Record) -> Option<String> {
        let view = self.view.lock().unwrap();
        category_of(&view.categories, record.plan.category.as_deref(), record.content_name())
            .map(|category| category.id.clone())
    }

    /// `None` if it is settled. `name` is that of the file, or missing for a folder.
    fn directory(&self, plan: &Plan, name: Option<&str>) -> Option<PathBuf> {
        let base = plan.base.as_ref()?;
        let view = self.view.lock().unwrap();
        let category = category_of(&view.categories, plan.category.as_deref(), name);
        // An absolute one takes the place of the other.
        let mut directory = category
            .filter(|category| !category.folder.is_empty())
            .map_or_else(|| base.clone(), |category| base.join(&category.folder));
        directory.extend(&plan.folder);
        Some(directory)
    }

    pub fn complete(&self, entry: &Entry, info: &mut DownloadInfo) {
        let record = &entry.record;
        let plan = &record.plan;
        info.category = self.category(record);
        info.start_at = plan.start_at.filter(|_| record.state == DownloadState::Queued);
        info.unpacked.clone_from(&plan.unpacked);
        if entry.copy_progress().is_some() {
            return;
        }
        let mut note = self.note(record);
        if record.state == DownloadState::Completed {
            if let Some(unpacking) = &entry.unpacking {
                info.state = DownloadState::Processing;
                info.downloaded = info.total.map_or(0, |total| unpacking.position().min(total));
                note = Some("Unpacking".to_owned());
            } else if entry.moves_next {
                info.state = DownloadState::Processing;
                note = Some(super::MOVING_NEXT.to_owned());
            } else if let Some(error) = &plan.unpack_error {
                note = Some(format!("Not unpacked: {error}"));
                info.error.clone_from(&note);
            } else if let Some(error) = &record.link.not_moved {
                note = Some(format!("Not moved: {error}"));
                info.error.clone_from(&note);
            }
        }
        if note.is_some() {
            info.text = display_text(&TextInput {
                state: info.state,
                total: info.total,
                downloaded: info.downloaded,
                speed: info.speed,
                eta_seconds: info.eta_seconds,
                error: info.error.as_deref(),
                uploaded: info.uploaded,
                upload_speed: info.upload_speed,
                note: note.as_deref(),
            });
        }
    }
}

fn category_of<'a>(
    categories: &'a [Category],
    chosen: Option<&str>,
    name: Option<&str>,
) -> Option<&'a Category> {
    // It may have been deleted in the meantime.
    let chosen = chosen.and_then(|chosen| categories.iter().find(|category| category.id == chosen));
    chosen.or_else(|| categories.iter().find(|category| name.is_some_and(|name| category.holds(name))))
}

/// The engine's part for plans.
pub(super) struct Plans {
    pub outlook: Arc<Outlook>,
    pub status: EngineStatus,
    /// What the clients know.
    sent: EngineStatus,
    timing: PlanTiming,
    /// When the clock was looked at.
    now: u64,
    /// When something changes by itself.
    next: Option<u64>,
    /// Something was running or queued, and so many were paused.
    before: (bool, usize),
    /// What ran last was paused by the user, who has not finished with it.
    is_interrupted: bool,
}

impl Plans {
    pub fn new(clock: Arc<dyn Clock>, timing: PlanTiming) -> Self {
        Self {
            outlook: Outlook::new(clock),
            status: EngineStatus::default(),
            sent: EngineStatus::default(),
            timing,
            now: 0,
            next: None,
            before: (false, 0),
            is_interrupted: false,
        }
    }

    /// Bytes per second for all downloads together.
    pub fn speed_limit(&self, settings: &Settings) -> u64 {
        if self.status.is_slow { settings.slow_limit } else { settings.speed_limit }
    }
}

impl Engine {
    pub fn status(&self) -> EngineStatus {
        self.inner.lock().plans.status.clone()
    }

    /// Whoever runs the engine carries it out, see [`Self::take_when_done`].
    pub fn set_when_done(&self, action: WhenDone) -> EngineStatus {
        let mut state = self.inner.lock();
        (state.plans.status.when_done, state.plans.status.when_done_at) = (action, None);
        state.plans.is_interrupted = false;
        self.inner.follow_plans(&mut state);
        state.plans.status.clone()
    }

    /// What is to be done now that everything has ended. Tells it only once, and forgets it. Ask every
    /// second while there is a [`EngineStatus::when_done_at`].
    pub fn take_when_done(&self) -> Option<WhenDone> {
        let mut state = self.inner.lock();
        self.inner.follow_plans(&mut state);
        state.plans.status.when_done_at.filter(|at| *at <= state.plans.now)?;
        let action = std::mem::take(&mut state.plans.status.when_done);
        state.plans.status.when_done_at = None;
        self.inner.send_status(&mut state);
        Some(action)
    }

    /// Whether anything is loaded, sent, checked, unpacked or moved right now.
    pub fn is_running(&self) -> bool {
        let is_running =
            |entry: &Entry| entry.live.is_some() || entry.unpacking.is_some() || entry.is_moving();
        self.inner.lock().downloads.values().any(is_running)
    }

    /// Everything that is not on disk yet, for a computer that is about to stop.
    pub async fn save(&self) {
        self.inner.save_statistics().await;
        self.inner.save_torrents().await;
    }

    /// Changes the place among the queued downloads of the same priority.
    pub async fn move_in_queue(&self, id: DownloadId, to: QueueMove) -> Result<DownloadInfo> {
        let changed = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            if entry.record.state != DownloadState::Queued {
                return Err(Error::WrongState("only queued downloads have a place in the queue"));
            }
            entry.has_yielded = false;
            let changed = state.move_in_queue(id, to);
            self.inner.send(EngineEvent::Updated(state.entry(id)?.info()));
            changed
        };
        let _ = self.inner.save_all(&changed).await;
        self.get(id)
    }

    /// `None` starts it as soon as there is a place. A running download goes back into the queue with its
    /// progress, and a paused one joins it.
    pub async fn set_start_at(&self, id: DownloadId, start_at: Option<u64>) -> Result<DownloadInfo> {
        let _turn = self.inner.turn(id).await?;
        let (is_running, joins) = {
            let mut state = self.inner.lock();
            let start_at = state.plans.checked_start(start_at)?;
            let entry = state.entry(id)?;
            if entry.record.state.has_file() {
                return Err(Error::WrongState("this download is already finished"));
            }
            entry.record.plan.start_at = start_at;
            entry.record.plan.ignores_hours = false;
            let is_running = entry.live.is_some() && start_at.is_some();
            (is_running, entry.record.state.can_resume() && start_at.is_some())
        };
        if is_running {
            self.inner.stop(&[id], DownloadState::Queued).await;
        } else if joins {
            self.inner.enqueue(&[id]).await;
        } else {
            {
                let mut state = self.inner.lock();
                self.inner.send(EngineEvent::Updated(state.entry(id)?.info()));
                self.inner.start_queued(&mut state);
            }
            let _ = self.inner.save(id).await;
        }
        self.get(id)
    }
}

impl Plans {
    /// Without times that have passed.
    fn checked_start(&self, start_at: Option<u64>) -> Result<Option<u64>> {
        let now = self.outlook.clock.now();
        match start_at {
            Some(at) if at > now.saturating_add(MAX_AHEAD) => {
                Err(Error::Invalid("this time is too far ahead".into()))
            }
            start_at => Ok(start_at.filter(|at| *at > now)),
        }
    }
}

impl State {
    /// The plan of a new download and its folder, as far as the name is known.
    pub(super) fn plan(&self, request: &AddRequest, name: &str, is_folder: bool) -> Result<(Plan, PathBuf)> {
        if let Some(category) = request.category.as_ref().filter(|category| !category.is_empty())
            && !self.settings.categories.iter().any(|known| known.id == *category)
        {
            return Err(Error::Invalid(format!("there is no category {category}")));
        }
        let folder = request.folder.as_deref().and_then(filename::sanitize);
        let is_sorted = request.directory.is_none() && self.settings.sort_into_folders;
        let plan = Plan {
            start_at: self.plans.checked_start(request.start_at)?,
            category: request.category.clone().filter(|category| !category.is_empty()),
            base: is_sorted.then(|| self.settings.download_dir.clone()),
            folder,
            unpack: request.unpack,
            ..Plan::default()
        };
        let directory =
            self.plans.outlook.directory(&plan, (!is_folder).then_some(name)).unwrap_or_else(|| {
                let chosen = request.directory.as_ref().unwrap_or(&self.settings.download_dir);
                let mut directory = chosen.clone();
                directory.extend(&plan.folder);
                directory
            });
        Ok((plan, directory))
    }

    /// Call before a file or folder is created, once its name is known.
    pub(super) fn settle_directory(&mut self, id: DownloadId, name: &str) -> Result<PathBuf> {
        let outlook = self.plans.outlook.clone();
        let record = &mut self.entry(id)?.record;
        let name = record.content_name().is_some().then_some(name);
        if let Some(directory) = outlook.directory(&record.plan, name) {
            record.directory = directory;
        }
        Ok(record.directory.clone())
    }

    /// It is not its time yet.
    pub(super) fn has_to_wait(&self, record: &Record) -> bool {
        record.plan.start_at.is_some_and(|at| at > self.plans.now)
            || self.plans.status.waits_until.is_some() && !record.plan.ignores_hours
    }

    /// Whoever pauses a download does not want it before its hours any more.
    pub(super) fn forget_wishes(&mut self, ids: &[DownloadId]) {
        for id in ids {
            if let Some(entry) = self.downloads.get_mut(id) {
                entry.record.plan.ignores_hours = false;
            }
        }
    }

    /// The user wants it now. True if that is all that kept it from running.
    pub(super) fn waive_plans(&mut self, id: DownloadId) -> Result<bool> {
        let is_closed = self.plans.status.waits_until.is_some();
        let was_waiting = {
            let record = &self.entry(id)?.record;
            record.state == DownloadState::Queued
                && (record.plan.start_at.is_some() || is_closed && !record.plan.ignores_hours)
        };
        let plan = &mut self.entry(id)?.record.plan;
        (plan.start_at, plan.ignores_hours) = (None, is_closed);
        Ok(was_waiting)
    }

    /// Returns those whose place has changed.
    fn move_in_queue(&mut self, id: DownloadId, to: QueueMove) -> Vec<DownloadId> {
        let Some(priority) = self.downloads.get(&id).map(|entry| entry.record.priority) else {
            return Vec::new();
        };
        let queued = self.downloads.values().map(|entry| &entry.record);
        let mut queue: Vec<(u64, DownloadId)> = queued
            .filter(|record| record.state == DownloadState::Queued && record.priority == priority)
            .map(|record| (record.queue_position, record.id))
            .collect();
        queue.sort_unstable();
        let Some(from) = queue.iter().position(|(_, other)| *other == id) else { return Vec::new() };
        let to = match to {
            QueueMove::First => 0,
            QueueMove::Earlier => from.saturating_sub(1),
            QueueMove::Later => (from + 1).min(queue.len() - 1),
            QueueMove::Last => queue.len() - 1,
        };
        let mut order: Vec<DownloadId> = queue.iter().map(|(_, id)| *id).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        let mut changed = Vec::new();
        for ((position, before), id) in queue.into_iter().zip(order) {
            if before != id
                && let Some(entry) = self.downloads.get_mut(&id)
            {
                entry.record.queue_position = position;
                changed.push(id);
            }
        }
        changed
    }

    fn is_pending(&self) -> bool {
        self.downloads.values().any(|entry| {
            let state = entry.record.state;
            let is_local = entry.unpacking.is_some() || entry.is_moving();
            state.is_active() || state == DownloadState::Queued || is_local
        })
    }
}

impl Entry {
    pub(super) fn info(&self) -> DownloadInfo {
        let mut info = self.plain_info();
        self.outlook.complete(self, &mut info);
        info
    }
}

impl Inner {
    /// Brings everything in line with the clock and the settings. Call after each change of the settings
    /// or of the list; `start_queued` does.
    pub(super) fn follow_plans(self: &Arc<Self>, state: &mut State) {
        if state.shutting_down {
            return;
        }
        let clock = state.plans.outlook.clock.clone();
        let now = clock.now();
        let (hours, slow_hours) = (state.settings.download_hours, state.settings.slow_hours);
        let closes = |window: &TimeWindow| open_until(window, &*clock, now).filter(|_| window.is_on);
        let opens = |window: &TimeWindow| {
            window.is_on.then(|| opens_at(window, &*clock, now)).flatten().filter(|at| *at > now)
        };
        let waits_until = opens(&hours);
        state.plans.now = now;
        state.plans.status.waits_until = waits_until;
        state.plans.status.is_slow = state.settings.slow_now || closes(&slow_hours).is_some();
        {
            let mut view = state.plans.outlook.view.lock().unwrap();
            (view.hours, view.waits_until) = (hours, waits_until);
            if view.categories != state.settings.categories {
                view.categories.clone_from(&state.settings.categories);
            }
        }
        let paused = state.downloads.values().filter(|entry| entry.record.state == DownloadState::Paused);
        let (is_pending, paused) = (state.is_pending(), paused.count());
        state.plans.count_down(is_pending, paused);
        self.send_status(state);
        self.limiter.set_rate(state.plans.speed_limit(&state.settings));

        self.update_notes(state);
        self.stop_waiting_ones(state);

        let queued = state.downloads.values().filter(|entry| entry.record.state == DownloadState::Queued);
        let own = [waits_until, closes(&hours), opens(&slow_hours), closes(&slow_hours)];
        // It is forgotten if nobody has carried it out by then.
        let done_at = state.plans.status.when_done_at;
        let done_at = done_at.map(|at| if at > now { at } else { at.saturating_add(TOO_LATE + 1) });
        let next = own
            .into_iter()
            .chain([done_at, self.follow_trackers(state, now)])
            .chain(queued.map(|entry| entry.record.plan.start_at))
            .flatten()
            .filter(|at| *at > now)
            .min();
        if next != state.plans.next {
            state.plans.next = next;
            self.planner.notify_one();
        }
    }

    fn send_status(&self, state: &mut State) {
        if state.plans.status != state.plans.sent {
            state.plans.sent.clone_from(&state.plans.status);
            self.send(EngineEvent::Status(state.plans.status.clone()));
        }
    }

    /// Drops plans whose time has come, and tells when the reason for waiting has changed.
    fn update_notes(self: &Arc<Self>, state: &mut State) {
        let (now, is_open) = (state.plans.now, state.plans.status.waits_until.is_none());
        let mut changed = Vec::new();
        for entry in state.downloads.values_mut() {
            let plan = &mut entry.record.plan;
            let is_queued = entry.record.state == DownloadState::Queued;
            let is_due = is_queued && plan.start_at.take_if(|at| *at <= now).is_some();
            if is_due | (is_open && std::mem::take(&mut plan.ignores_hours)) {
                changed.push(entry.record.id);
            }
            let note = entry.outlook.note(&entry.record);
            if note != entry.note {
                entry.note = note;
                self.send(EngineEvent::Updated(entry.info()));
            }
        }
        if !changed.is_empty() {
            let inner = self.clone();
            self.runtime.spawn(async move { inner.save_all(&changed).await });
        }
    }

    /// They go back into the queue with their progress.
    fn stop_waiting_ones(&self, state: &mut State) {
        let has_to_wait = |entry: &&Entry| {
            // What only keeps the disk busy may come to its end.
            let is_local = entry.record.torrent.is_none()
                && matches!(entry.record.state, DownloadState::Checking | DownloadState::Processing);
            entry.live.is_some() && !is_local && state.has_to_wait(&entry.record)
        };
        let ids: Vec<_> = state.downloads.values().filter(has_to_wait).map(|entry| entry.record.id).collect();
        for id in ids {
            if let Some(live) = state.downloads.get_mut(&id).and_then(|entry| entry.live.as_mut())
                && !live.is_ending()
            {
                live.then = DownloadState::Queued;
                let _ = live.stop.send(true);
            }
        }
    }

    /// Runs as long as the engine.
    pub(super) fn watch_the_clock(self: &Arc<Self>) {
        self.runtime.spawn(watch_the_clock(Arc::downgrade(self), self.planner.clone()));
    }
}

impl Plans {
    fn count_down(&mut self, is_pending: bool, paused: usize) {
        if is_pending {
            self.is_interrupted = false;
        } else if self.before.0 {
            self.is_interrupted = paused > self.before.1;
        }
        self.before = (is_pending, paused);
        let status = &mut self.status;
        let latest = self.now + self.timing.countdown.as_secs();
        status.when_done_at = match status.when_done_at {
            _ if status.when_done == WhenDone::Nothing || is_pending || self.is_interrupted => None,
            Some(at) if self.now > at.saturating_add(TOO_LATE) => {
                status.when_done = WhenDone::Nothing;
                None
            }
            // The clock may have been set back.
            at => Some(at.unwrap_or(latest).min(latest)),
        };
    }
}

async fn watch_the_clock(inner: Weak<Inner>, planner: Arc<Notify>) {
    loop {
        let pause = {
            let Some(inner) = inner.upgrade() else { return };
            let mut state = inner.lock();
            if state.shutting_down {
                return;
            }
            inner.start_queued(&mut state);
            let check = state.plans.timing.check;
            let now = state.plans.now;
            state.plans.next.map(|next| Duration::from_secs(next.saturating_sub(now)).min(check))
        };
        tokio::select! {
            () = sleep(pause.unwrap_or_default()), if pause.is_some() => {}
            () = planner.notified() => {}
        }
    }
}
