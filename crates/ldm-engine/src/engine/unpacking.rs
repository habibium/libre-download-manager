//! Unpacks finished archives into a folder next to them.
//!
//! A download stays completed meanwhile; only clients see it as being processed. So whatever goes wrong here,
//! the archive is not touched.

use std::fs::{self, File};
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use ldm_archive::{Error as Failure, Limits};
use ldm_types::{DownloadId, DownloadInfo, EngineEvent};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};
use tokio::time::{MissedTickBehavior, interval};

use super::{Engine, Entry, Inner, State};
use crate::error::Error;
use crate::store::Record;
use crate::worker::disk_error;
use crate::{Result, disk, filename};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);
/// An archive that takes the engine down with it must not do that for ever.
const MAX_ATTEMPTS: u8 = 2;
/// Far above what the usual methods make of real files.
const MAX_RATIO: u64 = 200;
const ALWAYS_FINE: u64 = 10_000_000_000;
/// The drive is not filled to the last byte.
const SPARE: u64 = 100_000_000;
const MAX_ENTRIES: u64 = 1_000_000;
const FEW_ENTRIES: u64 = 10_000;
const BYTES_PER_ENTRY: u64 = 20;
const MAX_NUMBER: u32 = 9999;
/// For the largest dictionaries that programs offer without being asked for more.
const MEMORY: usize = if cfg!(any(target_os = "android", target_os = "ios", target_pointer_width = "32")) {
    128 * 1024 * 1024
} else {
    512 * 1024 * 1024
};

/// Saved before it begins.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Attempt {
    /// Next to the archive, with a name that nobody else has.
    folder: String,
    count: u8,
}

pub(super) struct Unpacking {
    position: AtomicU64,
    stop: AtomicBool,
    /// For one that is still waiting for its turn.
    stopped: Notify,
    ended: watch::Receiver<()>,
}

impl Unpacking {
    pub fn position(&self) -> u64 {
        self.position.load(Ordering::Relaxed)
    }

    /// Tells when it has ended.
    pub fn stop(&self) -> watch::Receiver<()> {
        self.stop.store(true, Ordering::Relaxed);
        self.stopped.notify_one();
        self.ended.clone()
    }
}

/// All that is needed for it.
struct Job {
    directory: PathBuf,
    filename: String,
    /// Where it is unpacked before it gets its name.
    folder: PathBuf,
    url: String,
    referrer: Option<String>,
    deletes: bool,
    unpacking: Arc<Unpacking>,
}

struct Unpacked {
    folder: PathBuf,
    is_file_gone: bool,
}

impl Engine {
    /// Unpacks a finished archive into a folder next to it. Returns at once.
    pub async fn unpack(&self, id: DownloadId) -> Result<DownloadInfo> {
        let _turn = self.inner.turn(id).await?;
        let mut state = self.inner.lock();
        let deletes = state.settings.delete_unpacked;
        let entry = state.entry(id)?;
        let refusal = match entry.record.content_name() {
            _ if !entry.record.state.has_file() => "only finished downloads can be unpacked",
            _ if entry.unpacking.is_some() => "this archive is being unpacked already",
            _ if entry.is_moving() => "this archive is on its way to another folder",
            _ if entry.record.plan.is_file_gone => "the archive was deleted after unpacking it",
            Some(name) if ldm_archive::is_rar(name) => "RAR archives need another program",
            Some(name) if ldm_archive::is_archive(name) => {
                self.inner.start_unpacking(entry, deletes);
                self.inner.start_queued(&mut state);
                return state.entry(id).map(|entry| entry.info());
            }
            _ => "this is not an archive that can be unpacked",
        };
        Err(Error::WrongState(refusal))
    }
}

impl State {
    /// Whether it goes on with this, now that the file is complete.
    pub(super) fn is_to_unpack(&self, record: &Record) -> bool {
        record.plan.unpack.unwrap_or(self.settings.unpack)
            && record.content_name().is_some_and(ldm_archive::is_archive)
    }
}

impl Inner {
    /// Call with the state locked, before the clients hear that the download has ended.
    pub(super) fn start_unpacking(self: &Arc<Self>, entry: &mut Entry, deletes: bool) {
        let record = &mut entry.record;
        let mut attempt = record.plan.unpacking.take().unwrap_or_default();
        // The same one again, so that whatever a crash has left in it is not forgotten.
        if attempt.folder.is_empty() {
            let unique = RandomState::new().hash_one(record.id);
            attempt.folder = format!(".{}.{unique:016x}.part", folder_for(&record.filename));
        }
        let (running, ended) = watch::channel(());
        let unpacking = Arc::new(Unpacking {
            position: AtomicU64::new(0),
            stop: AtomicBool::new(false),
            stopped: Notify::new(),
            ended,
        });
        let job = Job {
            directory: record.directory.clone(),
            filename: record.filename.clone(),
            folder: record.directory.join(&attempt.folder),
            url: record.url.clone(),
            referrer: record.referrer().map(str::to_owned),
            // Others still get a torrent from this file.
            deletes: deletes && record.torrent.is_none(),
            unpacking: unpacking.clone(),
        };
        record.plan.unpacking = Some(attempt);
        record.plan.unpack_error = None;
        entry.unpacking = Some(unpacking);
        self.send(EngineEvent::Updated(entry.info()));

        let (inner, id) = (self.clone(), entry.record.id);
        self.runtime.spawn(async move {
            inner.run_unpacking(id, job).await;
            drop(running);
        });
    }

    async fn run_unpacking(self: &Arc<Self>, id: DownloadId, job: Job) {
        // One after the other, because each of them keeps a processor and the drive busy.
        let permit = tokio::select! {
            permit = self.unpacking.acquire() => permit.ok(),
            () = job.unpacking.stopped.notified() => None,
        };
        let has_begun = permit.is_some();
        // Waiting is no attempt.
        if has_begun
            && let Some(entry) = self.lock().downloads.get_mut(&id)
            && let Some(attempt) = &mut entry.record.plan.unpacking
        {
            attempt.count += 1;
        }
        // Only a folder that the state knows about is deleted after a crash.
        let result = match self.save(id).await {
            Ok(()) => {
                let mut work = self.runtime.spawn_blocking(move || run(&job));
                let mut ticks = interval(PROGRESS_INTERVAL);
                ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
                loop {
                    tokio::select! {
                        result = &mut work => {
                            break result.unwrap_or_else(|_| Err(Some("internal error".to_owned())));
                        }
                        _ = ticks.tick() => {
                            if let Some(entry) = self.lock().downloads.get(&id) {
                                self.send(EngineEvent::Updated(entry.info()));
                            }
                        }
                    }
                }
            }
            Err(error) => Err(Some(disk_error(&error))),
        };
        {
            let mut state = self.lock();
            let is_shutting_down = state.shutting_down;
            let Some(entry) = state.downloads.get_mut(&id) else { return };
            entry.unpacking = None;
            let plan = &mut entry.record.plan;
            match result {
                // It goes on with the next start.
                Err(None) if is_shutting_down => {
                    if has_begun {
                        plan.unpacking = Some(Attempt::default());
                    }
                }
                result => {
                    plan.unpacking = None;
                    match result {
                        Ok(unpacked) => {
                            plan.is_file_gone = unpacked.is_file_gone;
                            plan.unpacked = Some(unpacked.folder);
                        }
                        Err(error) => plan.unpack_error = error,
                    }
                }
            }
            self.send(EngineEvent::Updated(entry.info()));
            self.start_queued(&mut state);
        }
        let _ = self.save(id).await;
    }

    /// Takes up what the last engine has left behind.
    pub(super) fn continue_unpacking(self: &Arc<Self>, state: &mut State) {
        let deletes = state.settings.delete_unpacked;
        for entry in state.downloads.values_mut() {
            let record = &mut entry.record;
            let Some(attempt) = record.plan.unpacking.as_ref() else { continue };
            if attempt.count < MAX_ATTEMPTS && record.state.has_file() {
                self.start_unpacking(entry, deletes);
                continue;
            }
            let folder = (!attempt.folder.is_empty()).then(|| record.directory.join(&attempt.folder));
            record.plan.unpacking = None;
            record.plan.unpack_error = Some("it did not come to an end twice".to_owned());
            let (inner, id) = (self.clone(), record.id);
            self.runtime.spawn(async move {
                if let Some(folder) = folder {
                    let _ = inner.runtime.spawn_blocking(move || fs::remove_dir_all(folder)).await;
                }
                inner.save(id).await
            });
        }
    }

    /// Ends the unpacking of these downloads and removes what is there of it. Tells whether there was any.
    pub(super) async fn stop_unpacking(&self, ids: &[DownloadId]) -> bool {
        let ended: Vec<_> = {
            let state = self.lock();
            let entries = ids.iter().filter_map(|id| state.downloads.get(id));
            entries.filter_map(|entry| Some(entry.unpacking.as_ref()?.stop())).collect()
        };
        let any = !ended.is_empty();
        self.wait_for(ended).await;
        any
    }
}

/// The name of an archive without its ending.
fn folder_for(archive: &str) -> String {
    filename::sanitize(ldm_archive::folder_name(archive)).unwrap_or_else(|| "archive".to_owned())
}

/// `Err(None)` if it was stopped.
fn run(job: &Job) -> Result<Unpacked, Option<String>> {
    let _ = fs::remove_dir_all(&job.folder);
    if job.unpacking.stop.load(Ordering::Relaxed) {
        return Err(None);
    }
    let result = unpack(job);
    let _ = fs::remove_dir_all(&job.folder);
    result.map_err(|error| match error {
        Failure::Stopped => None,
        Failure::Io(error) if error.kind() == io::ErrorKind::NotFound => {
            Some("the archive is not at its place any more".to_owned())
        }
        Failure::Io(error) => Some(disk_error(&error)),
        other => Some(other.to_string()),
    })
}

fn unpack(job: &Job) -> Result<Unpacked, Failure> {
    let archive = job.directory.join(&job.filename);
    let size = fs::metadata(&archive).map_err(Failure::Io)?.len();
    let free = disk::free_space(&job.directory).unwrap_or(u64::MAX).saturating_sub(SPARE);
    let bytes = size.saturating_mul(MAX_RATIO).max(ALWAYS_FINE);
    let limits = Limits {
        bytes: bytes.min(free),
        entries: (FEW_ENTRIES + size / BYTES_PER_ENTRY).min(MAX_ENTRIES),
        memory: MEMORY,
    };
    fs::create_dir(&job.folder).map_err(Failure::Io)?;
    let content = ldm_archive::unpack(&archive, &job.folder, limits, job).map_err(|error| match error {
        Failure::TooLarge if free < bytes => Failure::Io(io::ErrorKind::StorageFull.into()),
        error => error,
    })?;
    if job.deletes {
        disk::sync_all_of(&job.folder).map_err(Failure::Io)?;
    }
    let folder = move_to_its_place(job, &content.root).map_err(Failure::Io)?;
    let mut is_file_gone = false;
    // The archive stays the only place for whatever was left out.
    if job.deletes && content.left_out == 0 {
        disk::sync_parent(&folder).map_err(Failure::Io)?;
        is_file_gone = fs::remove_file(&archive).is_ok();
    }
    Ok(Unpacked { folder, is_file_gone })
}

fn move_to_its_place(job: &Job, content: &Path) -> io::Result<PathBuf> {
    let name = folder_for(&job.filename);
    for number in 0..=MAX_NUMBER {
        // What looks like an extension belongs to the name of a folder.
        let name = if number == 0 { name.clone() } else { format!("{name} ({number})") };
        let target = job.directory.join(name);
        match disk::rename_folder_new(content, &target) {
            Ok(()) => return Ok(target),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("there are too many folders with this name"))
}

impl ldm_archive::Host for Job {
    fn clean(&self, name: &str) -> String {
        filename::for_this_system(name)
    }

    /// Programs in there are as strange as the archive itself.
    fn finished(&self, file: &File, path: &Path) -> io::Result<()> {
        disk::mark(file, path, &self.url, self.referrer.as_deref());
        if self.deletes && !disk::SYNCS_ALL_AT_ONCE { disk::sync_data(file) } else { Ok(()) }
    }

    fn goes_on(&self, position: u64) -> bool {
        self.unpacking.position.store(position, Ordering::Relaxed);
        !self.unpacking.stop.load(Ordering::Relaxed)
    }
}
