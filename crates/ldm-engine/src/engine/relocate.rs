//! Renames and moves the file of a download, whatever state that is in.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::{fs, io};

use ldm_types::{DownloadId, DownloadInfo, DownloadState, EngineEvent, Kind};
use tokio::time::{Duration, MissedTickBehavior, interval};

use super::{Engine, Entry, Inner, joined, run_blocking};
use crate::error::Error;
use crate::store::{Home, Record, ignore_missing};
use crate::worker::disk_error;
use crate::{Result, disk, filename, moving};

const MAX_NUMBER: u32 = 9999;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(300);

const NOT_RESPONDING: &str = "the drive with this file does not respond. Try again when it does";

/// How far a file is that is being copied to another drive.
#[derive(Default)]
pub(super) struct Copied {
    /// Within a drive, there is nothing to see.
    is_shown: AtomicBool,
    pub bytes: AtomicU64,
    pub total: AtomicU64,
    pub is_cancelled: AtomicBool,
}

/// What a download has on disk, by its name in the folder.
#[derive(Clone, PartialEq, Eq)]
enum Thing {
    Nothing,
    /// Finished.
    File(String),
    /// With the stretches that hold data.
    Part(String, Vec<(u64, u64)>),
    /// Of a torrent. Its client finds everything else by the name of the folder.
    Folder(String),
}

impl Engine {
    /// Renames or moves the file, finished or not. Never overwrites anything: a name that is taken gets a
    /// number. Returns when that is done, which takes a while if it goes to another drive. Pausing or
    /// cancelling the download ends that, and the file stays where it was.
    pub async fn relocate(
        &self,
        id: DownloadId,
        filename: Option<String>,
        directory: Option<PathBuf>,
    ) -> Result<DownloadInfo> {
        if directory.as_deref().is_some_and(|directory| !directory.is_absolute()) {
            return Err(Error::Invalid("the download folder must be an absolute path".into()));
        }
        let filename = match filename {
            Some(name) => {
                let name = filename::sanitize(&name);
                Some(name.ok_or_else(|| Error::Invalid("this is not possible as a file name".into()))?)
            }
            None => None,
        };
        // Whoever has asked may go away, but a file must not stay halfway.
        let inner = self.inner.clone();
        let work = self.inner.runtime.spawn(async move { inner.relocate(id, filename, directory).await });
        joined(work.await.map(Ok))??;
        self.get(id)
    }
}

impl Inner {
    pub(super) async fn relocate(
        self: &Arc<Self>,
        id: DownloadId,
        filename: Option<String>,
        directory: Option<PathBuf>,
    ) -> Result<()> {
        let _turn = self.turn(id).await?;
        let is_folder = self.is_folder(id).await?;
        let Some((name, directory)) = self.change_while_running(id, filename, directory, is_folder)? else {
            let _ = self.save(id).await;
            return Ok(());
        };
        let before = self.lock().entry(id)?.record.state;
        let was_running = self.lock().entry(id)?.live.is_some();
        if was_running && !self.stop(&[id], DownloadState::Paused).await {
            return Err(Error::Io(io::Error::new(io::ErrorKind::TimedOut, NOT_RESPONDING)));
        }
        let result = self.move_to(id, name, directory, is_folder).await;
        if was_running {
            let mut state = self.lock();
            let has_to_wait = state.downloads.get(&id).is_some_and(|entry| state.has_to_wait(&entry.record));
            let is_held = state.held || state.shutting_down || has_to_wait;
            if let Ok(entry) = state.entry(id) {
                let is_complete = entry.record.torrent.as_ref().is_some_and(|torrent| torrent.is_complete);
                match (before, entry.record.state) {
                    (DownloadState::Seeding, DownloadState::Completed) if is_complete => {
                        entry.record.state = DownloadState::Seeding;
                    }
                    (_, DownloadState::Paused) => entry.record.state = DownloadState::Queued,
                    _ => {}
                }
                self.send(EngineEvent::Updated(entry.info()));
                if entry.record.state == DownloadState::Queued && !is_held {
                    // It had a place before.
                    self.start(entry);
                    self.measure_regularly(&mut state);
                }
            }
            self.start_queued(&mut state);
        }
        let _ = self.save(id).await;
        result
    }

    /// Settles what does not need the disk, or not now. `None` if that is all.
    fn change_while_running(
        &self,
        id: DownloadId,
        filename: Option<String>,
        directory: Option<PathBuf>,
        is_folder: bool,
    ) -> Result<Option<(String, PathBuf)>> {
        let mut state = self.lock();
        let entry = state.entry(id)?;
        let is_unfinished = !entry.record.state.has_file();
        if is_unfinished && entry.info().kind == Kind::Media {
            return Err(Error::WrongState("a video can only be moved when it is finished"));
        }
        if entry.unpacking.is_some() {
            return Err(Error::WrongState("this archive is being unpacked. Move it when that is done"));
        }
        if entry.record.plan.is_file_gone {
            return Err(Error::WrongState("the archive was deleted after unpacking it"));
        }
        let record = &mut entry.record;
        let name = match filename {
            Some(name) if is_folder => name,
            Some(name) => with_extension(&name, &record.filename),
            None => record.filename.clone(),
        };
        let directory = directory.unwrap_or_else(|| record.directory.clone());
        if name == record.filename && directory == record.directory && record.link.move_later.is_none() {
            return Ok(None);
        }
        let is_transfer = entry.live.is_some() && record.torrent.is_none() && !record.finalizing;
        if !is_transfer {
            return Ok(Some((name, directory)));
        }
        let is_elsewhere = directory != record.directory;
        let can_go_on = record.remote.as_ref().is_some_and(|remote| remote.ranges);
        if is_elsewhere && can_go_on {
            return Ok(Some((name, directory)));
        }
        // The partial file keeps its name until the end, when the new one is given.
        record.filename = name;
        record.filename_fixed = true;
        // Everything would be lost if this one was interrupted, so its folder has to wait as well.
        record.link.move_later = is_elsewhere.then_some(directory);
        self.send(EngineEvent::Updated(entry.info()));
        Ok(None)
    }

    async fn is_folder(self: &Arc<Self>, id: DownloadId) -> Result<bool> {
        if self.lock().entry(id)?.record.torrent.is_none() {
            return Ok(false);
        }
        let inner = self.clone();
        let facts = run_blocking(&self.runtime, move || Ok(inner.load_facts(id))).await?;
        Ok(facts.is_some_and(|facts| !facts.is_file))
    }

    /// Nothing else may happen to the download meanwhile.
    async fn move_to(
        self: &Arc<Self>,
        id: DownloadId,
        name: String,
        directory: PathBuf,
        is_folder: bool,
    ) -> Result<()> {
        let copied = Arc::new(Copied::default());
        let record = {
            let mut state = self.lock();
            let entry = state.entry(id)?;
            entry.copied = Some(copied.clone());
            entry.record.clone()
        };
        let result = self.move_thing(id, &record, name, directory, is_folder, &copied).await;
        {
            let mut state = self.lock();
            let entry = state.entry(id)?;
            entry.copied = None;
            entry.record.link.moving_to = None;
            if result.is_ok() {
                entry.record.link.move_later = None;
            }
            self.send(EngineEvent::Updated(entry.info()));
            // It was left out of the queue.
            self.start_queued(&mut state);
        }
        let _ = self.save(id).await;
        result.map_err(|error| match error {
            Error::Io(error) if error.kind() == io::ErrorKind::Interrupted => {
                Error::WrongState("the file was not moved, because somebody has stopped that")
            }
            Error::Io(error) => Error::Io(io::Error::new(error.kind(), disk_error(&error))),
            other => other,
        })
    }

    async fn move_thing(
        self: &Arc<Self>,
        id: DownloadId,
        record: &Record,
        name: String,
        directory: PathBuf,
        is_folder: bool,
        copied: &Arc<Copied>,
    ) -> Result<()> {
        let old = record.directory.clone();
        let thing = thing_of(record, is_folder);
        let (is_same_folder, folder) = (directory == old, directory.clone());
        let thing = run_blocking(&self.runtime, move || {
            fs::create_dir_all(&folder)?;
            present(&old, thing)
        })
        .await?;
        let Some(thing) = thing else {
            return Err(Error::WrongState("the file is not where it was any more"));
        };
        for number in 0..=MAX_NUMBER {
            let name = match (is_folder, number) {
                (true, 0) => name.clone(),
                (true, _) => format!("{name} ({number})"),
                _ => filename::numbered(&name, number),
            };
            if is_same_folder && name == record.filename {
                return Ok(());
            }
            let home =
                Home { directory: directory.clone(), part: Some(disk::part_name(&name)), filename: name };
            if !self.reserve(id, &home).await? {
                continue;
            }
            let (from, to) = (record.directory.clone(), home.clone());
            let origin = (record.url.clone(), record.referrer().map(str::to_owned));
            let (work_thing, progress) = (thing.clone(), copied.clone());
            let work = move || move_on_disk(&from, &to, &work_thing, &origin, &progress);
            let leftovers = match self.show_while(id, copied, work).await {
                Ok(leftovers) => leftovers,
                // Somebody else was quicker.
                Err(Error::Io(error)) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            {
                let mut state = self.lock();
                let entry = state.entry(id)?;
                entry.record.settle_at(home, !matches!(thing, Thing::Nothing));
                self.send(EngineEvent::Updated(entry.info()));
            }
            // The state has to know the new place before the old one is gone.
            self.save(id).await?;
            let _ = run_blocking(&self.runtime, move || leftovers.remove()).await;
            return Ok(());
        }
        Err(Error::Io(io::Error::other("there are too many files with this name")))
    }

    /// False if somebody has one of the names.
    async fn reserve(self: &Arc<Self>, id: DownloadId, home: &Home) -> Result<bool> {
        let names = [Some(&home.filename), home.part.as_ref()].into_iter().flatten();
        let paths: Vec<PathBuf> = names.map(|name| home.directory.join(name)).collect();
        let is_free = run_blocking(&self.runtime, move || {
            Ok(paths.iter().all(|path| path.symlink_metadata().is_err()))
        });
        if !is_free.await? {
            return Ok(false);
        }
        {
            let mut state = self.lock();
            if state.is_claimed(id, &home.directory, home.part.as_deref().unwrap_or_default()) {
                return Ok(false);
            }
            state.entry(id)?.record.link.moving_to = Some(home.clone());
        }
        self.save(id).await?;
        Ok(true)
    }

    /// Reports how far the work is, if it takes long.
    async fn show_while<T: Send + 'static>(
        self: &Arc<Self>,
        id: DownloadId,
        copied: &Copied,
        work: impl FnOnce() -> io::Result<T> + Send + 'static,
    ) -> Result<T> {
        let mut work = self.runtime.spawn_blocking(work);
        let mut ticks = interval(PROGRESS_INTERVAL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        ticks.tick().await;
        loop {
            tokio::select! {
                result = &mut work => return joined(result),
                _ = ticks.tick() => {
                    if copied.total.load(Ordering::Relaxed) > 0 {
                        copied.is_shown.store(true, Ordering::Relaxed);
                        if let Ok(entry) = self.lock().entry(id) {
                            self.send(EngineEvent::Updated(entry.info()));
                        }
                    }
                }
            }
        }
    }
}

impl Entry {
    pub(super) fn is_moving(&self) -> bool {
        self.copied.is_some()
    }

    /// The state and progress of a copy that takes long.
    pub(super) fn copy_progress(&self) -> Option<(u64, u64)> {
        let copied = self.copied.as_ref().filter(|copied| copied.is_shown.load(Ordering::Relaxed))?;
        Some((copied.bytes.load(Ordering::Relaxed), copied.total.load(Ordering::Relaxed)))
    }

    /// The file stays where it was. False if it is not being copied.
    pub(super) fn cancel_copy(&self) -> bool {
        let copied = self.copied.as_ref();
        copied.map(|copied| copied.is_cancelled.store(true, Ordering::Relaxed)).is_some()
    }
}

impl super::State {
    /// Another download has this partial file, or is about to.
    pub(super) fn is_claimed(&self, id: DownloadId, directory: &Path, part: &str) -> bool {
        self.downloads.values().map(|entry| &entry.record).filter(|other| other.id != id).any(|other| {
            other.part.as_deref() == Some(part) && other.directory == directory
                || other
                    .link
                    .moving_to
                    .as_ref()
                    .is_some_and(|home| home.part.as_deref() == Some(part) && home.directory == directory)
        })
    }
}

impl Record {
    fn settle_at(&mut self, home: Home, has_files: bool) {
        if self.directory != home.directory {
            // Somebody has chosen, so it is not sorted into the folder of a category any more.
            self.plan.base = None;
        }
        self.directory = home.directory;
        self.filename = home.filename;
        self.filename_fixed = true;
        self.link.move_later = None;
        self.link.moving_to = None;
        // Without files the names are free again, and are claimed at the start.
        let has_part = self.part.is_some() && has_files;
        self.part = home.part.filter(|_| has_part);
        if let Some(torrent) = &mut self.torrent {
            torrent.is_claimed &= has_files;
        }
    }

    /// Finds out where a file is that was being moved when the engine ended without notice.
    pub(super) fn finish_move(&mut self) {
        let Some(home) = self.link.moving_to.take() else { return };
        let is_part = self.part.is_some() && self.torrent.is_none();
        let exists = |directory: &Path, filename: &str, part: Option<&String>| {
            part.is_some_and(|part| directory.join(part).exists())
                || !is_part && directory.join(filename).exists()
        };
        let is_at_old_place = exists(&self.directory, &self.filename, self.part.as_ref());
        let part = home.part.as_ref().map(|part| home.directory.join(part));
        if is_at_old_place {
            // An unfinished copy.
            let leftover = part.filter(|_| home.directory != self.directory);
            if let Some(leftover) = leftover {
                let _ = moving::remove(&leftover);
            }
        } else if exists(&home.directory, &home.filename, home.part.as_ref()) {
            self.settle_at(home, true);
        }
    }
}

fn thing_of(record: &Record, is_folder: bool) -> Thing {
    let name = record.filename.clone();
    let part = |stretches| record.part.clone().map_or(Thing::Nothing, |part| Thing::Part(part, stretches));
    match &record.torrent {
        Some(torrent) if !torrent.is_claimed => Thing::Nothing,
        Some(_) if is_folder => Thing::Folder(name),
        Some(torrent) if torrent.is_complete => Thing::File(name),
        Some(torrent) => part(vec![(0, torrent.total.unwrap_or(0))]),
        None if record.state.has_file() => Thing::File(name),
        None => part(record.spans.iter().map(|span| (span.start, span.done)).collect()),
    }
}

/// What is really there. `None` if something is missing that nobody can fetch again.
fn present(directory: &Path, thing: Thing) -> io::Result<Option<Thing>> {
    let (Thing::File(name) | Thing::Part(name, _) | Thing::Folder(name)) = &thing else {
        return Ok(Some(thing));
    };
    match directory.join(name).symlink_metadata() {
        Ok(_) => Ok(Some(thing)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !directory.is_dir() {
                // Most likely on a drive that is not plugged in right now.
                return Err(io::ErrorKind::NotConnected.into());
            }
            Ok(matches!(thing, Thing::Part(..)).then_some(Thing::Nothing))
        }
        Err(error) => Err(error),
    }
}

/// What is still at the old place after a copy.
enum Leftovers {
    Nothing,
    File(PathBuf),
    Tree(moving::Tree),
}

impl Leftovers {
    fn remove(self) -> io::Result<()> {
        match self {
            Self::Nothing => Ok(()),
            Self::File(path) => ignore_missing(fs::remove_file(path)),
            Self::Tree(tree) => tree.remove(),
        }
    }
}

/// Nothing is there under the new names. If somebody creates one meanwhile, this fails.
fn move_on_disk(
    from: &Path,
    home: &Home,
    thing: &Thing,
    (url, referrer): &(String, Option<String>),
    copied: &Copied,
) -> io::Result<Leftovers> {
    let target = home.directory.join(&home.filename);
    let part = home.directory.join(home.part.as_deref().unwrap_or_default());
    let (source, goal) = match thing {
        Thing::Nothing => return Ok(Leftovers::Nothing),
        Thing::File(name) | Thing::Folder(name) => (from.join(name), &target),
        Thing::Part(name, _) => (from.join(name), &part),
    };
    match disk::rename_new(&source, goal) {
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {}
        result => {
            result?;
            disk::sync_parent(goal)?;
            disk::sync_parent(&source)?;
            return Ok(Leftovers::Nothing);
        }
    }
    let progress = |bytes: u64| {
        copied.bytes.fetch_add(bytes, Ordering::Relaxed);
        !copied.is_cancelled.load(Ordering::Relaxed)
    };
    // Complete files get their name only when they are complete here as well.
    let result = (|| match thing {
        Thing::Part(_, stretches) => {
            copied.total.store(stretches.iter().map(|(start, end)| end - start).sum(), Ordering::Relaxed);
            moving::copy_file(&source, &part, Some(stretches), &progress)?;
            Ok(Leftovers::File(source.clone()))
        }
        Thing::Folder(_) => {
            let tree = moving::Tree::of(&source)?;
            copied.total.store(tree.size(), Ordering::Relaxed);
            tree.copy_to(&part, &progress)?;
            disk::rename_new(&part, &target)?;
            Ok(Leftovers::Tree(tree))
        }
        _ => {
            copied.total.store(fs::metadata(&source)?.len(), Ordering::Relaxed);
            let file = moving::copy_file(&source, &part, None, &progress)?;
            disk::complete(&file, &part, url, referrer.as_deref())?;
            drop(file);
            disk::rename_new(&part, &target)?;
            Ok(Leftovers::File(source.clone()))
        }
    })();
    if result.is_err() {
        let _ = moving::remove(&part);
    }
    disk::sync_parent(goal)?;
    result
}

/// Users leave the end away because they do not see it, or do not mean to change it.
fn with_extension(name: &str, old: &str) -> String {
    let (_, new_extension) = filename::split_extension(name);
    let (_, old_extension) = filename::split_extension(old);
    // "Version 1.2" and "Dr. No" have none.
    let is_extension = new_extension.len() > 1
        && new_extension.chars().skip(1).all(|c| c.is_ascii_alphanumeric() || c == '.')
        && new_extension.chars().any(|c| c.is_ascii_alphabetic());
    let is_part_number = |extension: &str| {
        extension.len() == 4 && extension.bytes().skip(1).all(|digit| digit.is_ascii_digit())
    };
    if is_extension || is_part_number(new_extension) && is_part_number(old_extension) {
        return name.to_owned();
    }
    let name = format!("{name}{old_extension}");
    filename::sanitize(&name).unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the state is found after a crash in the middle.
    #[test]
    fn an_interrupted_move() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = (root.path().join("old"), root.path().join("new"));
        for (part, there, files, is_moved) in [
            // Renamed, but not noted yet.
            (Some("a.part"), "b.part", vec!["new/b.part"], true),
            (None, "b", vec!["new/b"], true),
            // Copied halfway.
            (Some("a.part"), "b.part", vec!["old/a.part", "new/b.part"], false),
            (None, "b.part", vec!["old/a", "new/b.part"], false),
            // Not even begun, and a file of somebody else has the name since then.
            (None, "b", vec!["old/a", "new/b"], false),
            // On a drive that is not there.
            (Some("a.part"), "b.part", vec![], false),
        ] {
            fs::create_dir_all(&old).unwrap();
            fs::create_dir_all(&new).unwrap();
            for file in &files {
                fs::write(root.path().join(file), "x").unwrap();
            }
            let mut record = Record::new(1, 1);
            (record.directory, record.filename) = (old.clone(), "a".into());
            record.part = part.map(str::to_owned);
            record.link.moving_to =
                Some(Home { directory: new.clone(), filename: "b".into(), part: Some("b.part".into()) });
            record.finish_move();
            assert!(record.link.moving_to.is_none());
            let expected = if is_moved { (&new, "b") } else { (&old, "a") };
            assert_eq!((&record.directory, record.filename.as_str()), expected, "{files:?}");
            assert_eq!(record.part.is_some(), part.is_some());
            // What was copied halfway is gone, and nothing else.
            let is_leftover = !is_moved && there == "b.part" && files.len() == 2;
            assert_eq!(new.join(there).exists(), !files.is_empty() && !is_leftover, "{files:?}");
            assert!(is_moved || files.is_empty() || old.join(part.unwrap_or("a")).exists());
            fs::remove_dir_all(&old).unwrap();
            fs::remove_dir_all(&new).unwrap();
        }
    }

    #[test]
    fn the_extension_stays() {
        for (new, old, name) in [
            ("b", "a.zip", "b.zip"),
            ("b.zip", "a.zip", "b.zip"),
            ("b.7z", "a.zip", "b.7z"),
            ("b", "a.tar.gz", "b.tar.gz"),
            ("Version 1.2", "a.iso", "Version 1.2.iso"),
            ("Dr. No", "a.mkv", "Dr. No.mkv"),
            ("b", "a", "b"),
            ("b.002", "a.001", "b.002"),
            ("b.2024", "a.pdf", "b.2024.pdf"),
        ] {
            assert_eq!(with_extension(new, old), name);
        }
    }
}
