//! The files of one torrent. Everything in here blocks.
//!
//! A selected file is `<name>.part` until all of its pieces are checked and on disk. A piece that
//! reaches into a file nobody wants keeps that part in one hidden file, so that it can still be
//! checked and sent. The state only ever claims what has been synced before.

pub mod layout;
pub mod state;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

use ldm_engine::{TorrentHost, TorrentInsight, TorrentPlace, files};
use sha1::{Digest, Sha1};

use self::state::{Fingerprint, State, Status};
use crate::bitfield::Bitfield;
use crate::metainfo::{BLOCK, Hash, Metainfo};

/// Torrents may hold more files than a process may open.
const MAX_HANDLES: usize = 32;
const READ_BUFFER: usize = 256 * 1024;
/// Of a state that was not closed properly, compared before it is trusted.
const SAMPLES: usize = 24;
const MAX_NUMBER: u32 = 9999;
/// Cannot collide, since no name of a stranger starts with a dot.
const SPILL: &str = ".unselected.part";

pub struct Storage {
    meta: Arc<Metainfo>,
    root: PathBuf,
    state: Mutex<State>,
    handles: Mutex<Vec<(Home, Arc<File>)>>,
    /// Held while files change their names or are deleted.
    structure: Mutex<()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Home {
    File(usize),
    Spill,
}

/// Pieces that are said to be there, but have to be looked at first.
pub struct Doubts {
    pub pieces: Vec<u32>,
    /// A few of many: if one of them is wrong, all are in doubt.
    pub is_sample: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    More,
    /// The piece is complete and matches its hash.
    Good,
    /// It was complete but wrong, and is gone again.
    Bad,
}

impl Storage {
    pub fn open(meta: Arc<Metainfo>, place: &TorrentPlace) -> io::Result<(Self, Doubts)> {
        let mut state = State::load(&meta, place);
        // From the first save on, the state no longer counts as closed.
        state.is_changed = true;
        let root = root(&meta, place);
        if state.has_progress() && !place.directory.is_dir() {
            // Most likely on a drive that is not plugged in right now.
            return Err(io::ErrorKind::NotConnected.into());
        }
        let doubts = look_at_files(&meta, &root, &mut state);
        let storage = Self {
            meta,
            root,
            state: Mutex::new(state),
            handles: Mutex::default(),
            structure: Mutex::default(),
        };
        storage.apply_selection(place.selected.as_deref())?;
        Ok((storage, doubts))
    }

    /// Without looking at the disk. Also returns the progress.
    pub fn describe(meta: &Metainfo, place: &TorrentPlace) -> (TorrentInsight, (u64, u64)) {
        let mut state = State::load(meta, place);
        state.choose(meta, place.selected.as_deref());
        let (map, downloaded) = (state.map(meta), state.stored(meta));
        (TorrentInsight { map, downloaded, ..TorrentInsight::default() }, state.progress(meta))
    }

    pub fn delete(meta: &Metainfo, place: &TorrentPlace, finished: bool) -> io::Result<()> {
        let state = State::load(meta, place);
        let root = root(meta, place);
        let mut folders = BTreeSet::new();
        for (index, file) in state.files.iter().enumerate() {
            if meta.files[index].is_padding {
                continue;
            }
            let (part, target) = (root.join(&file.part), root.join(&file.name));
            let was_renamed = is_renamed(meta, &state, index, &part, &target);
            remove_file(&part)?;
            if finished && (file.status != Status::Open || was_renamed) {
                remove_file(&target)?;
            }
            if !meta.is_file {
                let inside = Path::new(&file.name).ancestors().skip(1);
                folders.extend(inside.map(|folder| root.join(folder)));
            }
        }
        if !meta.is_file {
            remove_file(&root.join(SPILL))?;
        }
        // The deepest first; those that still hold something refuse to go.
        for folder in folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
        Ok(())
    }

    /// From the last run, if there was one.
    pub fn peers(&self) -> Vec<SocketAddr> {
        self.lock().peers.clone()
    }

    /// To begin with next time.
    pub fn remember_peers(&self, peers: Vec<SocketAddr>) {
        self.lock().peers = peers;
    }

    pub fn have(&self) -> Bitfield {
        self.lock().have.clone()
    }

    pub fn has(&self, piece: u32) -> bool {
        self.lock().have.get(piece)
    }

    /// Missing pieces of selected files.
    pub fn wanted(&self) -> Bitfield {
        self.lock().wanted(&self.meta)
    }

    /// Blocks on disk that belong to unfinished pieces.
    pub fn partial(&self) -> Vec<(u32, Bitfield)> {
        self.lock().partial.iter().map(|(&piece, blocks)| (piece, blocks.clone())).collect()
    }

    /// Bytes of the selected files that are there, and their size.
    pub fn progress(&self) -> (u64, u64) {
        self.lock().progress(&self.meta)
    }

    /// Whether every selected file has its final name.
    pub fn is_complete(&self) -> bool {
        self.lock().is_complete(&self.meta)
    }

    /// Whether some wait for their final name.
    pub fn has_finished_files(&self) -> bool {
        !self.lock().finished(&self.meta).is_empty()
    }

    /// For [`TorrentInsight`].
    pub fn map_and_files(&self) -> (Vec<u8>, Vec<u64>) {
        let state = self.lock();
        (state.map(&self.meta), state.stored(&self.meta))
    }

    pub fn write_block(&self, piece: u32, block: u32, data: &[u8]) -> io::Result<Written> {
        {
            let state = self.lock();
            if state.has_block(piece, block) || !state.is_wanted(&self.meta, piece) {
                return Ok(Written::More);
            }
        }
        let start = self.meta.piece_start(piece) + u64::from(block * BLOCK);
        let homes = self.write(piece, start, data)?;
        let is_full = {
            let mut state = self.lock();
            state.dirty.extend(homes);
            state.add_block(&self.meta, piece, block)
        };
        if !is_full {
            return Ok(Written::More);
        }
        let is_good = self.matches(piece)?;
        let mut state = self.lock();
        if is_good {
            state.finish_piece(&self.meta, piece);
            Ok(Written::Good)
        } else {
            state.forget_piece(&self.meta, piece);
            Ok(Written::Bad)
        }
    }

    pub fn read(&self, piece: u32, offset: u32, buffer: &mut [u8]) -> io::Result<()> {
        let start = self.meta.piece_start(piece) + u64::from(offset);
        for part in self.parts(start, buffer.len()) {
            let target = &mut buffer[part.range.clone()];
            match self.home(piece, part.file, false) {
                None => target.fill(0),
                Some((home, spill_start)) => {
                    let position = match home {
                        Home::File(_) => part.position,
                        Home::Spill => {
                            spill_start + (start + part.range.start as u64) - self.meta.piece_start(piece)
                        }
                    };
                    files::read_at(&*self.handle(home, false)?, target, position)?;
                }
            }
        }
        Ok(())
    }

    /// Tells apart what was sent for the blocks of a piece at different times.
    pub fn digests(&self, piece: u32) -> io::Result<Vec<u64>> {
        let mut buffer = vec![0; BLOCK as usize];
        let digest = |block: u32| {
            let data = &mut buffer[..self.meta.block_size(piece, block) as usize];
            self.read(piece, block * BLOCK, data)?;
            let digest: Hash = Sha1::digest(data).into();
            Ok(u64::from_le_bytes(digest[..8].try_into().expect("eight bytes")))
        };
        (0..self.meta.blocks(piece)).map(digest).collect()
    }

    /// Compares a doubtful piece with its hash and corrects the state.
    pub fn check(&self, piece: u32) -> bool {
        if self.matches(piece).unwrap_or(false) {
            self.lock().finish_piece(&self.meta, piece);
            return true;
        }
        let mut disowned = Vec::new();
        {
            let mut state = self.lock();
            state.forget_piece(&self.meta, piece);
            for (index, file) in self.meta.files_in(self.meta.piece_start(piece), self.piece_end(piece)) {
                if state.files[index].status == Status::Done {
                    // Whoever has changed a finished file since then may keep it.
                    let was_ours = state.is_known;
                    state.files[index].status = if was_ours { Status::Foreign } else { Status::Open };
                    self.meta.pieces_of(file).for_each(|piece| state.forget_piece(&self.meta, piece));
                    state.recount_file(&self.meta, index);
                    disowned.push(Home::File(index));
                }
            }
        }
        disowned.into_iter().for_each(|home| self.close(home));
        false
    }

    /// All that is said to be there.
    pub fn doubt_everything(&self) -> Vec<u32> {
        self.lock().have.ones().collect()
    }

    /// Moves the data that stays into its new place and deletes the rest of files that nobody wants
    /// any more. Finished ones stay.
    pub fn select(&self, selected: &[u32]) -> io::Result<()> {
        self.apply_selection(Some(selected))
    }

    fn apply_selection(&self, selected: Option<&[u32]>) -> io::Result<()> {
        let _structure = self.structure.lock().unwrap();
        let (added, dropped) = self.lock().compare_selection(&self.meta, selected);
        for &index in &added {
            let saved = self.shared_parts(index)?;
            self.lock().files[index].selected = true;
            self.write_shared_parts(index, saved)?;
        }
        for &index in &dropped {
            let saved = self.shared_parts(index)?;
            self.lock().files[index].selected = false;
            let saved: Vec<_> = {
                let mut state = self.lock();
                state.forget_inside(&self.meta, index);
                saved.into_iter().filter(|(piece, _)| state.is_needed(&self.meta, *piece)).collect()
            };
            self.write_shared_parts(index, saved)?;
            self.close(Home::File(index));
            let part = self.root.join(&self.lock().files[index].part);
            remove_file(&part)?;
            self.remove_empty_folders(&part);
        }
        if !added.is_empty() || !dropped.is_empty() {
            let mut state = self.lock();
            state.recount(&self.meta);
            state.is_changed = true;
        }
        Ok(())
    }

    /// The parts of an unfinished file in pieces that it shares with others.
    fn shared_parts(&self, index: usize) -> io::Result<Vec<(u32, Vec<u8>)>> {
        let file = &self.meta.files[index];
        let pieces = self.meta.pieces_of(file);
        let mut ends = vec![pieces.start, pieces.end.saturating_sub(1)];
        ends.dedup();
        let mut saved = Vec::new();
        for piece in ends {
            if pieces.is_empty() || !self.lock().has_any(piece) {
                continue;
            }
            let (start, end) = self.overlap(piece, index);
            let mut data = vec![0; (end - start) as usize];
            let offset = (start - self.meta.piece_start(piece)) as u32;
            // Parts that never arrived may lie beyond the end of the file with the leftovers.
            match self.read(piece, offset, &mut data) {
                Err(error)
                    if matches!(error.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::NotFound) =>
                {
                    self.lock().forget_piece(&self.meta, piece);
                }
                read => {
                    read?;
                    saved.push((piece, data));
                }
            }
        }
        Ok(saved)
    }

    fn write_shared_parts(&self, index: usize, saved: Vec<(u32, Vec<u8>)>) -> io::Result<()> {
        for (piece, data) in saved {
            let homes = self.write(piece, self.overlap(piece, index).0, &data)?;
            self.lock().dirty.extend(homes);
        }
        Ok(())
    }

    fn overlap(&self, piece: u32, index: usize) -> (u64, u64) {
        let file = &self.meta.files[index];
        (file.start.max(self.meta.piece_start(piece)), file.end().min(self.piece_end(piece)))
    }

    /// Records what is on disk, and gives finished files their final names. The order matters: the
    /// state must never claim what a power failure could still take away.
    pub fn save(&self, host: &dyn TorrentHost) -> io::Result<()> {
        let (resume, dirty, finished) = {
            let mut state = self.lock();
            if !std::mem::take(&mut state.is_changed) {
                return Ok(());
            }
            (state.encode(&[]), std::mem::take(&mut state.dirty), state.finished(&self.meta))
        };
        let result = self.save_and_finish(host, resume, &dirty, &finished);
        if result.is_err() {
            let mut state = self.lock();
            state.dirty.extend(dirty);
            state.is_changed = true;
        }
        result
    }

    fn save_and_finish(
        &self,
        host: &dyn TorrentHost,
        resume: Vec<u8>,
        dirty: &BTreeSet<Home>,
        finished: &[usize],
    ) -> io::Result<()> {
        for &home in dirty {
            match self.handle(home, false) {
                Ok(file) => files::sync_data(&file)?,
                // Deleted since then, because nobody wants it any more.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        host.save(resume)?;
        if finished.is_empty() {
            return Ok(());
        }
        let _structure = self.structure.lock().unwrap();
        for &index in finished {
            if self.lock().files[index].selected {
                self.finish_file(index, host)?;
            }
        }
        let resume = self.lock().encode(&[]);
        host.save(resume)
    }

    fn finish_file(&self, index: usize, host: &dyn TorrentHost) -> io::Result<()> {
        let file = self.handle(Home::File(index), true)?;
        let part = self.root.join(&self.lock().files[index].part);
        files::complete(&file, &part, "", None)?;
        drop(file);
        self.close(Home::File(index));
        let wanted = self.lock().files[index].name.clone();
        let mut name = wanted.clone();
        for number in 1.. {
            let target = self.root.join(&name);
            match files::rename_new(&part, &target) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && number <= MAX_NUMBER => {}
                renamed => {
                    renamed?;
                    files::sync_parent(&target)?;
                    break;
                }
            }
            // Saved before renaming, so that the file is found after a crash.
            name = numbered_path(&wanted, number);
            let resume = {
                let mut state = self.lock();
                state.files[index].name = name.clone();
                state.encode(&[])
            };
            host.save(resume)?;
            if self.meta.is_file {
                host.rename(&name)?;
            }
        }
        let mut state = self.lock();
        state.files[index].status = Status::Done;
        state.recount_file(&self.meta, index);
        Ok(())
    }

    /// The last save of a run. Notes how the files look, to recognise them next time.
    pub fn close_all(&self, host: &dyn TorrentHost) -> io::Result<()> {
        self.save(host)?;
        self.handles.lock().unwrap().clear();
        if self.lock().is_complete(&self.meta) {
            self.drop_spill();
        }
        let resume = {
            let state = self.lock();
            let known = state.files.iter().enumerate().filter_map(|(index, file)| {
                let path = self.root.join(if file.status == Status::Open { &file.part } else { &file.name });
                fingerprint(&path).map(|print| (index, print))
            });
            state.encode(&known.collect::<Vec<_>>())
        };
        host.save(resume)
    }

    /// Only needed to send pieces of unselected files.
    fn drop_spill(&self) {
        let mut state = self.lock();
        let slots = std::mem::take(&mut state.spill);
        if slots.is_empty() {
            return;
        }
        slots.into_iter().for_each(|piece| {
            state.have.clear(piece);
        });
        let _ = fs::remove_file(self.root.join(SPILL));
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn piece_end(&self, piece: u32) -> u64 {
        self.meta.piece_start(piece) + u64::from(self.meta.piece_size(piece))
    }

    fn matches(&self, piece: u32) -> io::Result<bool> {
        let mut hasher = Sha1::new();
        let size = self.meta.piece_size(piece);
        let mut buffer = vec![0; READ_BUFFER.min(size as usize)];
        let mut offset = 0;
        while offset < size {
            let length = (size - offset).min(buffer.len() as u32);
            self.read(piece, offset, &mut buffer[..length as usize])?;
            hasher.update(&buffer[..length as usize]);
            offset += length;
        }
        Ok(<Hash>::from(hasher.finalize()) == *self.meta.hash(piece))
    }

    /// Returns where something was written.
    fn write(&self, piece: u32, start: u64, data: &[u8]) -> io::Result<Vec<Home>> {
        let mut homes = Vec::new();
        for part in self.parts(start, data.len()) {
            let Some((home, spill_start)) = self.home(piece, part.file, true) else { continue };
            let position = match home {
                // A finished file is right already, and must not hold unchecked data for a moment.
                Home::File(index) if self.lock().files[index].status == Status::Done => continue,
                Home::File(_) => part.position,
                Home::Spill => spill_start + (start + part.range.start as u64) - self.meta.piece_start(piece),
            };
            files::write_at(&*self.handle(home, true)?, &data[part.range], position)?;
            homes.push(home);
        }
        Ok(homes)
    }

    fn parts(&self, start: u64, length: usize) -> Vec<Part> {
        let end = start + length as u64;
        let overlaps = self.meta.files_in(start, end).map(|(index, file)| {
            let (from, to) = (start.max(file.start), end.min(file.end()));
            Part {
                file: index,
                position: from - file.start,
                range: (from - start) as usize..(to - start) as usize,
            }
        });
        overlaps.collect()
    }

    /// Where a file's part of a piece is kept, and where the piece starts in the file with the
    /// leftovers. `None` for padding.
    fn home(&self, piece: u32, file: usize, create: bool) -> Option<(Home, u64)> {
        if self.meta.files[file].is_padding {
            return None;
        }
        let mut state = self.lock();
        if state.files[file].is_kept() {
            return Some((Home::File(file), 0));
        }
        let slot = match state.spill.iter().position(|&other| other == piece) {
            Some(slot) => slot,
            None if create => {
                state.spill.push(piece);
                state.spill.len() - 1
            }
            // Beyond the end, so that reading fails.
            None => u32::MAX as usize,
        };
        Some((Home::Spill, slot as u64 * u64::from(self.meta.piece_length)))
    }

    fn handle(&self, home: Home, create: bool) -> io::Result<Arc<File>> {
        let mut handles = self.handles.lock().unwrap();
        if let Some(position) = handles.iter().position(|(other, _)| *other == home) {
            let entry = handles.remove(position);
            let file = entry.1.clone();
            handles.push(entry);
            return Ok(file);
        }
        let file = match home {
            Home::Spill => {
                let length = self.lock().spill.len() as u64 * u64::from(self.meta.piece_length);
                let path = self.root.join(SPILL);
                // Grows with every write.
                let length = length.max(fs::metadata(&path).map_or(0, |file| file.len()));
                if create { files::open_or_create(&path, length)? } else { open_to_write(&path)? }
            }
            Home::File(index) => {
                let (path, is_done) = {
                    let file = &self.lock().files[index];
                    let is_done = file.status != Status::Open;
                    (self.root.join(if is_done { &file.name } else { &file.part }), is_done)
                };
                match (is_done, create) {
                    (true, _) => File::open(path)?,
                    (false, true) => files::open_or_create(&path, self.meta.files[index].length)?,
                    (false, false) => open_to_write(&path)?,
                }
            }
        };
        let file = Arc::new(file);
        if handles.len() >= MAX_HANDLES {
            handles.remove(0);
        }
        handles.push((home, file.clone()));
        Ok(file)
    }

    fn close(&self, home: Home) {
        self.handles.lock().unwrap().retain(|(other, _)| *other != home);
    }

    fn remove_empty_folders(&self, path: &Path) {
        for folder in path
            .ancestors()
            .skip(1)
            .take_while(|folder| *folder != self.root && folder.starts_with(&self.root))
        {
            if fs::remove_dir(folder).is_err() {
                return;
            }
        }
    }
}

/// A stretch of data in one file.
struct Part {
    file: usize,
    position: u64,
    /// Within the data.
    range: std::ops::Range<usize>,
}

fn root(meta: &Metainfo, place: &TorrentPlace) -> PathBuf {
    if meta.is_file { place.directory.clone() } else { place.directory.join(&place.name) }
}

/// Finds out how far the state can be trusted. Pieces without their files are forgotten at once.
fn look_at_files(meta: &Metainfo, root: &Path, state: &mut State) -> Doubts {
    let has_state = state.is_known;
    let (mut lost, mut changed, mut present) = (Vec::new(), Vec::new(), Vec::new());
    for (index, file) in meta.files.iter().enumerate() {
        if file.is_padding {
            continue;
        }
        let (part, target) = (root.join(&state.files[index].part), root.join(&state.files[index].name));
        let has_length = |path: &Path| fingerprint(path).is_some_and(|found| found.length == file.length);
        // Without a state, a finished file is only recognised by its content.
        if is_renamed(meta, state, index, &part, &target)
            || (!has_state && !part.exists() && has_length(&target))
        {
            state.files[index].status = Status::Done;
        }
        if !state.files[index].is_kept() || file.length == 0 {
            continue;
        }
        let path = if state.files[index].status == Status::Open { &part } else { &target };
        match fingerprint(path) {
            Some(now) if now.length == file.length => {
                present.push(index);
                if state.fingerprints.get(&index).is_some_and(|before| *before != now) {
                    changed.push(index);
                }
            }
            _ => lost.push(index),
        }
    }
    if !has_state {
        // There may be data that nobody knows about, unless this is the first start.
        present.iter().for_each(|&index| state.expect_all(meta, index));
        state.recount(meta);
        return Doubts { pieces: state.have.ones().collect(), is_sample: false };
    }
    if fs::metadata(root.join(SPILL)).is_err() {
        for piece in std::mem::take(&mut state.spill) {
            state.forget_piece(meta, piece);
        }
    }
    for index in lost {
        state.files[index].status = Status::Open;
        meta.pieces_of(&meta.files[index]).for_each(|piece| state.forget_piece(meta, piece));
    }
    state.recount(meta);
    if state.fingerprints.is_empty() {
        return Doubts { pieces: sample(meta, state, &present), is_sample: true };
    }
    let mut pieces: Vec<u32> = changed
        .into_iter()
        .flat_map(|index| meta.pieces_of(&meta.files[index]))
        .filter(|&piece| state.have.get(piece))
        .collect();
    pieces.dedup();
    Doubts { pieces, is_sample: false }
}

/// Some pieces of as many files as possible.
fn sample(meta: &Metainfo, state: &State, present: &[usize]) -> Vec<u32> {
    let mut pieces = BTreeSet::new();
    let step = present.len().div_ceil(SAMPLES).max(1);
    let per_file = (SAMPLES / present.len().max(1)).max(1);
    for &index in present.iter().step_by(step) {
        let there: Vec<u32> =
            meta.pieces_of(&meta.files[index]).filter(|&piece| state.have.get(piece)).collect();
        pieces.extend((0..per_file.min(there.len())).map(|_| there[crate::random::below(there.len())]));
    }
    pieces.into_iter().collect()
}

/// The engine ended right after giving the file its name.
fn is_renamed(meta: &Metainfo, state: &State, index: usize, part: &Path, target: &Path) -> bool {
    let file = &meta.files[index];
    state.files[index].status == Status::Open
        && file.length > 0
        && meta.pieces_of(file).all(|piece| state.have.get(piece))
        && !part.exists()
        && fingerprint(target).is_some_and(|found| found.length == file.length)
}

fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let found = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    let modified = found.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    Some(Fingerprint { length: found.len(), modified: modified.map_or(0, |time| time.as_nanos() as i64) })
}

/// Handles are kept, so one that somebody has opened to read has to do for writing as well.
fn open_to_write(path: &Path) -> io::Result<File> {
    fs::OpenOptions::new().read(true).write(true).open(path)
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        // A folder on the way may be gone, or be a file of somebody else.
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
            Ok(())
        }
        result => result,
    }
}

fn numbered_path(path: &str, number: u32) -> String {
    match path.rsplit_once('/') {
        Some((folder, name)) => format!("{folder}/{}", files::numbered(name, number)),
        None => files::numbered(path, number),
    }
}

#[cfg(test)]
mod tests;
