//! The files of one torrent. Everything in here blocks.
//!
//! A selected file is `<name>.part` until all of its pieces are checked and on disk. A piece that
//! reaches into a file nobody wants keeps that part in one hidden file, so that it can still be
//! checked and sent.
//!
//! The state only ever claims what has been synced before, and is saved before anything is deleted
//! that it claims. A partial file is only created if there is none yet: one that is gone took its
//! data with it.
//!
//! A file is only gone if the system says that nothing has its name. Any other error may be over when
//! the drive is back, so it ends the run and leaves the saved state as it is.

pub mod layout;
pub mod state;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::UNIX_EPOCH;

use ldm_engine::{TorrentHost, TorrentInsight, TorrentPlace, files};
use sha1::{Digest, Sha1};

use self::state::{Doubt, FileState, State, Status};
use crate::bitfield::Bitfield;
use crate::metainfo::{BLOCK, Hash, Metainfo};

/// Torrents may hold more files than a process may open.
const MAX_HANDLES: usize = 32;
const READ_BUFFER: usize = 256 * 1024;
const MAX_NUMBER: u32 = 9999;
/// Cannot collide, since no name of a stranger starts with a dot.
const SPILL: &str = ".unselected.part";

pub struct Storage {
    meta: Arc<Metainfo>,
    root: PathBuf,
    state: Mutex<State>,
    handles: Mutex<Vec<(Home, Arc<File>)>>,
    /// The files that were opened, to notice when another one takes their place.
    identities: Mutex<HashMap<Home, files::Identity>>,
    /// Held while the state is saved and while files change their names or are deleted.
    structure: Mutex<()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Home {
    File(usize),
    Spill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    More,
    /// The piece is complete and matches its hash.
    Good,
    /// It was complete but wrong, and is gone again.
    Bad,
    /// Somebody has changed a finished file that holds a part of it. Other pieces may be gone as well.
    Spoiled,
}

impl Storage {
    /// Also returns the pieces that have to be compared before they can be trusted.
    pub fn open(
        meta: Arc<Metainfo>,
        place: &TorrentPlace,
        host: &dyn TorrentHost,
    ) -> io::Result<(Self, Vec<u32>)> {
        let mut state = State::load(&meta, place);
        state.is_changed = true;
        let had_progress = state.has_progress();
        let doubts = look_at_files(&meta, &root(&meta, place), &mut state);
        // Most likely on a drive that is not plugged in, or not any more since the look at the files.
        if had_progress && !place.directory.is_dir() {
            return Err(io::ErrorKind::NotConnected.into());
        }
        let doubts = doubts?;
        let storage = Self::new(meta, place, state);
        storage.remove_dropped()?;
        storage.apply_selection(place.selected.as_deref(), host)?;
        Ok((storage, doubts))
    }

    fn new(meta: Arc<Metainfo>, place: &TorrentPlace, state: State) -> Self {
        Self {
            root: root(&meta, place),
            meta,
            state: Mutex::new(state),
            handles: Mutex::default(),
            identities: Mutex::default(),
            structure: Mutex::default(),
        }
    }

    /// Without looking at the disk. Also returns the progress.
    pub fn describe(meta: &Metainfo, place: &TorrentPlace) -> (TorrentInsight, (u64, u64)) {
        let mut state = State::load(meta, place);
        state.choose(meta, place.selected.as_deref());
        let (map, downloaded) = (state.map(meta), state.stored(meta));
        (TorrentInsight { map, downloaded, ..TorrentInsight::default() }, state.progress(meta))
    }

    /// Only what is still as we have left it: whoever has edited a file wants to keep it.
    pub fn delete(meta: Arc<Metainfo>, place: &TorrentPlace, finished: bool) -> io::Result<()> {
        let chosen: Option<HashSet<u32>> =
            place.selected.as_ref().map(|files| files.iter().copied().collect());
        let is_chosen = |index: usize| chosen.as_ref().is_none_or(|files| files.contains(&(index as u32)));
        let storage = Self::new(meta.clone(), place, State::load(&meta, place));
        let files = storage.lock().files.clone();
        let (mut ours, mut folders, mut result) = (Vec::new(), BTreeSet::new(), Ok(()));
        for (index, file) in files.iter().enumerate().filter(|(index, _)| !meta.files[*index].is_padding) {
            let (part, target) = (storage.root.join(&file.part), storage.root.join(&file.name));
            let is_partial = file.status == Status::Open;
            if is_partial
                && file.has_part
                && storage.lock().has_all(&meta, index)
                && matches!(exists(&part), Ok(false))
            {
                // The engine ended right after giving it its name.
                storage.lock().files[index].status = Status::Done;
            }
            let is_done = storage.lock().files[index].status == Status::Done;
            if finished && is_done {
                match storage.is_untouched(index) {
                    Ok(true) => ours.push(target),
                    Ok(false) => {}
                    Err(error) => result = Err(error),
                }
            }
            // The last choice may not have been noted before a crash.
            if is_partial && (file.has_part || file.selected || is_chosen(index)) {
                ours.push(part);
            }
            if !meta.is_file {
                let inside = Path::new(&file.name).ancestors().skip(1);
                folders.extend(inside.map(|folder| storage.root.join(folder)));
            }
        }
        if !meta.is_file {
            ours.push(storage.root.join(SPILL));
        }
        // One that cannot be deleted is no reason to keep the others.
        for path in &ours {
            result = remove_file(path).and(result);
        }
        // The deepest first; those that still hold something refuse to go.
        for folder in folders.iter().rev() {
            let _ = fs::remove_dir(folder);
        }
        result
    }

    /// Whether a finished file still has the content of the torrent.
    fn is_untouched(&self, index: usize) -> io::Result<bool> {
        let file = &self.meta.files[index];
        let FileState { name, modified, is_unsure, .. } = self.lock().files[index].clone();
        let path = self.root.join(name);
        let Some(found) = modified_at(&path, file.length)? else { return Ok(false) };
        if Some(found) == modified && !is_unsure {
            return Ok(true);
        }
        // Another time alone says little, for instance after a copy from another drive. But what
        // cannot be compared as a whole may be the user's.
        for piece in self.meta.pieces_of(file) {
            if !present(self.is_right(piece))?.unwrap_or(false) {
                return Ok(false);
            }
        }
        Ok(true)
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
        let matches = self.matches(piece);
        if let Ok(true) = matches {
            self.lock().finish_piece(&self.meta, piece);
            return Ok(Written::Good);
        }
        // Whoever has sent the rest is not to blame then.
        if self.disown_changed(piece)? {
            return Ok(Written::Spoiled);
        }
        self.lock().forget_piece(&self.meta, piece);
        matches.map(|_| Written::Bad)
    }

    /// Finished files with a part of this piece that somebody has changed or deleted.
    fn disown_changed(&self, piece: u32) -> io::Result<bool> {
        let mut has_changed = false;
        for (index, file) in self.meta.files_in(self.meta.piece_start(piece), self.piece_end(piece)) {
            let mut state = self.lock();
            if state.files[index].status != Status::Done {
                continue;
            }
            let path = self.root.join(&state.files[index].name);
            let FileState { modified, is_unsure, .. } = state.files[index];
            if is_unsure || modified.is_none() || modified_at(&path, file.length)? != modified {
                let status = if exists(&path)? { Status::Foreign } else { Status::Open };
                if status == Status::Open && !self.root.is_dir() {
                    return Err(io::ErrorKind::NotConnected.into());
                }
                state.disown(&self.meta, index, status);
                drop(state);
                self.close(Home::File(index));
                has_changed = true;
            }
        }
        if has_changed {
            self.lock().forget_piece(&self.meta, piece);
        }
        Ok(has_changed)
    }

    /// For another user. `false` if the piece is not ours any more.
    pub fn read_for_others(&self, piece: u32, offset: u32, buffer: &mut [u8]) -> io::Result<bool> {
        let mut result = self.read(piece, offset, buffer);
        if result.is_err() {
            // A new choice of files may have moved it in the meantime.
            result = self.read(piece, offset, buffer);
        }
        if self.has(piece) { result.map(|()| true) } else { Ok(false) }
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
                    let file = self.handle(home, false);
                    let file = file.or_else(|error| self.just_renamed(home).ok_or(error))?;
                    files::read_at(&file, target, position)?;
                }
            }
        }
        Ok(())
    }

    pub fn drop_unfinished(&self, piece: u32) {
        if !self.has(piece) {
            self.lock().forget_piece(&self.meta, piece);
        }
    }

    /// Of all blocks of a piece.
    pub fn digests(&self, piece: u32) -> io::Result<Vec<u64>> {
        let mut buffer = vec![0; BLOCK as usize];
        let digest_of = |block: u32| {
            let data = &mut buffer[..self.meta.block_size(piece, block) as usize];
            self.read(piece, block * BLOCK, data)?;
            Ok(digest(data))
        };
        (0..self.meta.blocks(piece)).map(digest_of).collect()
    }

    /// Compares a doubtful piece with its hash and corrects the state. After an error, that must not
    /// be saved: it says nothing about this piece.
    pub fn check(&self, piece: u32) -> io::Result<bool> {
        // It may have gone together with another one.
        if !self.has(piece) {
            return Ok(false);
        }
        if self.is_right(piece)? {
            return Ok(true);
        }
        self.lock().forget_piece(&self.meta, piece);
        for (index, _) in self.meta.files_in(self.meta.piece_start(piece), self.piece_end(piece)) {
            let mut state = self.lock();
            let doubt = state.doubts.get(&Home::File(index)).copied();
            if let Some(doubt) = doubt.filter(|_| state.files[index].status == Status::Done) {
                // Whoever has changed a finished file since then may keep it.
                let was_ours = matches!(doubt, Doubt::Changed(_));
                state.disown(&self.meta, index, if was_ours { Status::Foreign } else { Status::Open });
                state.doubts.remove(&Home::File(index));
                drop(state);
                self.close(Home::File(index));
            }
        }
        Ok(false)
    }

    /// All doubtful pieces were compared.
    pub fn accept(&self) {
        let mut state = self.lock();
        for (home, doubt) in std::mem::take(&mut state.doubts) {
            let (Doubt::Changed(modified) | Doubt::Guessed(modified)) = doubt;
            *state.modified(home) = Some(modified);
            // A piece at its border may have gone with a neighbour, and nobody knows about its part.
            if let Home::File(index) = home
                && state.files[index].status == Status::Done
            {
                let is_unsure = !state.has_all(&self.meta, index);
                if is_unsure && matches!(doubt, Doubt::Guessed(_)) {
                    state.disown(&self.meta, index, Status::Open);
                } else {
                    state.files[index].is_unsure = is_unsure;
                }
            }
        }
        state.is_changed = true;
    }

    /// Moves the data that stays into its new place and deletes the rest of files that nobody wants
    /// any more. Finished ones stay.
    pub fn select(&self, selected: &[u32], host: &dyn TorrentHost) -> io::Result<()> {
        self.apply_selection(Some(selected), host)
    }

    fn apply_selection(&self, selected: Option<&[u32]>, host: &dyn TorrentHost) -> io::Result<()> {
        let _structure = self.structure.lock().unwrap();
        let (added, dropped) = self.lock().compare_selection(&self.meta, selected);
        if added.is_empty() && dropped.is_empty() {
            return Ok(());
        }
        // The state only follows once the data is there, so that an error leaves it right.
        for &index in &added {
            let part = self.root.join(&self.lock().files[index].part);
            let has_part = adopt(&part, self.meta.files[index].length)?;
            self.lock().files[index].has_part |= has_part;
            for (piece, data) in self.shared_parts(index)? {
                self.write_shared_part(Home::File(index), index, piece, &data)?;
            }
            self.lock().files[index].selected = true;
        }
        for &index in &dropped {
            for (piece, data) in self.shared_parts(index)? {
                if self.lock().is_needed_without(&self.meta, piece, index) {
                    self.write_shared_part(Home::Spill, index, piece, &data)?;
                }
            }
            let mut state = self.lock();
            state.files[index].selected = false;
            state.forget_inside(&self.meta, index);
        }
        {
            let mut state = self.lock();
            state.recount(&self.meta);
            state.is_changed = true;
        }
        // Otherwise a crash would leave partial files behind that nobody knows, or claims without data.
        self.record(host, true)?;
        self.remove_dropped()
    }

    /// The partial files of which the saved state claims nothing any more.
    fn remove_dropped(&self) -> io::Result<()> {
        let is_dropped = |file: &FileState| file.has_part && !file.selected && file.status == Status::Open;
        let dropped: Vec<(usize, PathBuf)> = {
            let state = self.lock();
            let dropped = state.files.iter().enumerate().filter(|(_, file)| is_dropped(file));
            dropped.map(|(index, file)| (index, self.root.join(&file.part))).collect()
        };
        for (index, part) in dropped {
            self.close(Home::File(index));
            remove_file(&part)?;
            self.remove_empty_folders(&part);
            let mut state = self.lock();
            (state.files[index].has_part, state.files[index].modified) = (false, None);
            state.doubts.remove(&Home::File(index));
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

    fn write_shared_part(&self, home: Home, index: usize, piece: u32, data: &[u8]) -> io::Result<()> {
        let start = self.overlap(piece, index).0;
        let position = match home {
            Home::File(_) => start - self.meta.files[index].start,
            Home::Spill => self.spill_start(piece, true) + start - self.meta.piece_start(piece),
        };
        files::write_at(&*self.handle(home, true)?, data, position)?;
        self.lock().dirty.insert(home);
        Ok(())
    }

    fn overlap(&self, piece: u32, index: usize) -> (u64, u64) {
        let file = &self.meta.files[index];
        (file.start.max(self.meta.piece_start(piece)), file.end().min(self.piece_end(piece)))
    }

    /// Records what is on disk, and gives finished files their final names.
    pub fn save(&self, host: &dyn TorrentHost) -> io::Result<()> {
        let _structure = self.structure.lock().unwrap();
        self.save_and_finish(host)
    }

    fn save_and_finish(&self, host: &dyn TorrentHost) -> io::Result<()> {
        let finished = self.lock().finished(&self.meta);
        if finished.is_empty() && !self.lock().is_changed {
            return Ok(());
        }
        // Nobody sends anything for these. The state has to know them before they get their names.
        for &index in finished.iter().filter(|&&index| self.meta.files[index].length == 0) {
            self.handle(Home::File(index), true)?;
        }
        self.record(host, true)?;
        for &index in &finished {
            self.finish_file(index, host)?;
        }
        // What has arrived in the meantime has to be on disk as well before it is claimed.
        if finished.is_empty() { Ok(()) } else { self.record(host, true) }
    }

    /// The order matters: the state must never claim what a power failure could still take away.
    /// `is_strict` is off after an error, when files may be missing.
    fn record(&self, host: &dyn TorrentHost, is_strict: bool) -> io::Result<()> {
        let (claims, dirty) = {
            let mut state = self.lock();
            state.is_changed = false;
            (state.encode_claims(), std::mem::take(&mut state.dirty))
        };
        let result = self.sync_and_save(host, claims, &dirty, is_strict);
        if result.is_err() {
            let mut state = self.lock();
            state.dirty.extend(dirty);
            state.is_changed = true;
        }
        result
    }

    fn sync_and_save(
        &self,
        host: &dyn TorrentHost,
        claims: Vec<u8>,
        dirty: &BTreeSet<Home>,
        is_strict: bool,
    ) -> io::Result<()> {
        for &home in dirty {
            match self.handle(home, false) {
                Ok(file) => {
                    files::sync_data(&file)?;
                    self.lock().note(home, modified(&file.metadata()?));
                }
                // Without a time, all of it is compared at the next start: what has its name by then
                // may have the time of an older one.
                Err(error) if error.kind() == io::ErrorKind::NotFound && !is_strict => {
                    *self.lock().modified(home) = None;
                }
                Err(error) => return Err(error),
            }
        }
        let resume = self.lock().with_times(claims);
        host.save(resume)
    }

    fn finish_file(&self, index: usize, host: &dyn TorrentHost) -> io::Result<()> {
        let home = Home::File(index);
        let part = self.root.join(&self.lock().files[index].part);
        let file = self.handle(home, false)?;
        if !self.is_at_its_place(home, &part)? {
            return Err(replaced());
        }
        files::complete(&file, &part, "", None)?;
        drop(file);
        self.close(home);
        let wanted = self.lock().files[index].name.clone();
        let mut name = wanted.clone();
        let mut target = self.root.join(&name);
        for number in 1.. {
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
            target = self.root.join(&name);
            self.lock().files[index].name = name.clone();
            self.record(host, true)?;
            if self.meta.is_file {
                host.rename(&name)?;
            }
        }
        let mut state = self.lock();
        let file = &mut state.files[index];
        (file.status, file.has_part) = (Status::Done, false);
        file.modified = modified_at(&target, self.meta.files[index].length)?;
        state.recount_file(&self.meta, index);
        state.is_changed = true;
        Ok(())
    }

    /// The last save of a run. After an error, files keep their partial names.
    pub fn close_all(&self, host: &dyn TorrentHost, is_sound: bool) -> io::Result<()> {
        let _structure = self.structure.lock().unwrap();
        if is_sound { self.save_and_finish(host) } else { self.record(host, false) }?;
        self.handles.lock().unwrap().clear();
        if is_sound && self.lock().is_complete(&self.meta) {
            self.drop_spill();
        }
        // Some systems only note the time when a file is closed.
        let opened: Vec<Home> = self.identities.lock().unwrap().keys().copied().collect();
        for home in opened {
            let path = {
                let mut state = self.lock();
                if state.modified(home).is_none() {
                    continue;
                }
                match home {
                    Home::File(index) if state.files[index].status == Status::Open => {
                        self.root.join(&state.files[index].part)
                    }
                    Home::File(_) => continue,
                    Home::Spill => self.root.join(SPILL),
                }
            };
            // If it cannot be read now, its older time leads to a comparison.
            if matches!(self.is_at_its_place(home, &path), Ok(true))
                && let Ok(found) = fs::metadata(&path)
            {
                self.lock().note(home, modified(&found));
            }
        }
        let resume = self.lock().encode();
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
        (state.has_spill, state.spill_modified) = (false, None);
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

    /// As [`Self::matches`], for files that others may have cut: one that ends too early is wrong.
    fn is_right(&self, piece: u32) -> io::Result<bool> {
        match self.matches(piece) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
            result => result,
        }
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
        if self.lock().files[file].is_kept() {
            return Some((Home::File(file), 0));
        }
        Some((Home::Spill, self.spill_start(piece, create)))
    }

    fn spill_start(&self, piece: u32, create: bool) -> u64 {
        let mut state = self.lock();
        let slot = match state.spill.iter().position(|&other| other == piece) {
            Some(slot) => slot,
            None if create => {
                state.spill.push(piece);
                state.spill.len() - 1
            }
            // Beyond the end, so that reading fails.
            None => u32::MAX as usize,
        };
        slot as u64 * u64::from(self.meta.piece_length)
    }

    /// With `create`, a partial file is created if there is none yet. One that was there and is gone
    /// is an error, since the state counts on its data.
    fn handle(&self, home: Home, create: bool) -> io::Result<Arc<File>> {
        let mut handles = self.handles.lock().unwrap();
        if let Some(position) = handles.iter().position(|(other, _)| *other == home) {
            let entry = handles.remove(position);
            let file = entry.1.clone();
            handles.push(entry);
            return Ok(file);
        }
        let (path, length, is_there, is_done) = {
            let state = self.lock();
            match home {
                Home::Spill => {
                    let length = state.spill.len() as u64 * u64::from(self.meta.piece_length);
                    (self.root.join(SPILL), length, state.has_spill, false)
                }
                Home::File(index) => {
                    let (file, length) = (&state.files[index], self.meta.files[index].length);
                    let is_done = file.status != Status::Open;
                    let name = if is_done { &file.name } else { &file.part };
                    (self.root.join(name), length, file.has_part, is_done)
                }
            }
        };
        if !create && !is_done && !is_there {
            // Nothing was ever written there.
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let is_new = !is_done && !is_there;
        let file = match (is_done, is_new) {
            (true, _) => File::open(&path)?,
            (_, true) => files::open_or_create(&path, length)?,
            _ => fs::OpenOptions::new().read(true).write(true).open(&path)?,
        };
        if !is_done {
            let identity = files::identity(&file)?;
            if home != Home::Spill && file.metadata()?.len() != length {
                return Err(replaced());
            }
            let mut identities = self.identities.lock().unwrap();
            if !is_new && identities.get(&home).is_some_and(|before| *before != identity) {
                return Err(replaced());
            }
            identities.insert(home, identity);
        }
        if is_new {
            let mut state = self.lock();
            *state.modified(home) = None;
            match home {
                Home::Spill => state.has_spill = true,
                Home::File(index) => state.files[index].has_part = true,
            }
        }
        let file = Arc::new(file);
        if handles.len() >= MAX_HANDLES {
            handles.remove(0);
        }
        handles.push((home, file.clone()));
        Ok(file)
    }

    /// The state only learns of the final name once that is safely on disk. Until then, others may
    /// already ask for something from the file.
    fn just_renamed(&self, home: Home) -> Option<Arc<File>> {
        let Home::File(index) = home else { return None };
        let path = self.root.join(&self.lock().files[index].name);
        let file = File::open(path).ok()?;
        let opened = self.identities.lock().unwrap().get(&home).copied()?;
        (files::identity(&file).ok()? == opened).then(|| Arc::new(file))
    }

    /// Whether the file that was opened is still the one with this name.
    fn is_at_its_place(&self, home: Home, path: &Path) -> io::Result<bool> {
        let opened = self.identities.lock().unwrap().get(&home).copied();
        Ok(present(files::identity_at(path))?.is_some_and(|found| opened == Some(found)))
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

/// Tells apart what was sent for the same block at different times.
pub fn digest(data: &[u8]) -> u64 {
    let digest: Hash = Sha1::digest(data).into();
    u64::from_le_bytes(digest[..8].try_into().expect("eight bytes"))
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

/// Finds out how far the state can be trusted. Returns pieces that are only there if the files are
/// still what they were.
fn look_at_files(meta: &Metainfo, root: &Path, state: &mut State) -> io::Result<Vec<u32>> {
    let has_state = state.is_known;
    let mut doubtful = BTreeSet::new();
    for (index, file) in meta.files.iter().enumerate().filter(|(_, file)| !file.is_padding) {
        let before = state.files[index].clone();
        let (part, target) = (root.join(&before.part), root.join(&before.name));
        let doubt = match before.status {
            Status::Open => {
                let is_known = before.selected || before.has_part;
                // The engine ended right after giving the file its name, or the state was lost.
                let may_be_done = !has_state || (before.has_part && state.has_all(meta, index));
                let look = |is_needed: bool, path: &Path| {
                    if is_needed { modified_at(path, file.length) } else { Ok(None) }
                };
                let has_part = exists(&part)?;
                let done = look(may_be_done && !has_part, &target)?;
                let partial = look(is_known, &part)?;
                state.files[index].has_part = partial.is_some() || (before.has_part && has_part);
                match (done, partial) {
                    (Some(modified), _) => {
                        (state.files[index].status, state.files[index].has_part) = (Status::Done, false);
                        Some(Doubt::Guessed(modified))
                    }
                    _ if !before.selected => None,
                    (_, Some(modified)) => {
                        (before.modified != Some(modified)).then_some(Doubt::Changed(modified))
                    }
                    _ => {
                        state.disown(meta, index, Status::Open);
                        state.files[index].has_part = adopt(&part, file.length)?;
                        None
                    }
                }
            }
            Status::Done => match modified_at(&target, file.length)? {
                Some(modified) => (before.modified != Some(modified)).then_some(Doubt::Changed(modified)),
                None => {
                    let is_there = exists(&target)?;
                    state.disown(meta, index, if is_there { Status::Foreign } else { Status::Open });
                    None
                }
            },
            Status::Foreign => {
                if !exists(&target)? {
                    state.disown(meta, index, Status::Open);
                }
                None
            }
        };
        if let Some(doubt) = doubt {
            state.doubts.insert(Home::File(index), doubt);
            doubtful.extend(meta.pieces_of(file));
            // There may be data that nobody knows about.
            if !has_state {
                state.expect_all(meta, index);
            }
        }
    }
    match present(fs::metadata(root.join(SPILL)))? {
        Some(found) if has_state => {
            state.has_spill = true;
            if state.spill_modified != Some(modified(&found)) {
                state.doubts.insert(Home::Spill, Doubt::Changed(modified(&found)));
                doubtful.extend(&state.spill);
            }
        }
        _ => {
            for piece in std::mem::take(&mut state.spill) {
                state.forget_piece(meta, piece);
            }
        }
    }
    state.recount(meta);
    Ok(doubtful.into_iter().filter(|&piece| state.have.get(piece)).collect())
}

/// Takes over a partial file from before a crash, or the one that reserves the name of a download.
/// Nothing in it counts. Returns whether there is one.
fn adopt(part: &Path, length: u64) -> io::Result<bool> {
    Ok(exists(part)? && files::open_or_create(part, length).map(|_| true)?)
}

/// `None` if nothing has the name.
fn present<T>(found: io::Result<T>) -> io::Result<Option<T>> {
    match found {
        // A folder on the way may be gone, or be a file of somebody else.
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
            Ok(None)
        }
        found => found.map(Some),
    }
}

/// Whether anything has this name, even a dangling link.
fn exists(path: &Path) -> io::Result<bool> {
    Ok(present(path.symlink_metadata())?.is_some())
}

/// Of a file with exactly this length.
fn modified_at(path: &Path, length: u64) -> io::Result<Option<i64>> {
    let found = present(fs::metadata(path))?.filter(|found| found.is_file() && found.len() == length);
    Ok(found.map(|found| modified(&found)))
}

fn modified(file: &fs::Metadata) -> i64 {
    let time = file.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    time.map_or(0, |time| time.as_nanos() as i64)
}

fn replaced() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "somebody has moved or replaced it")
}

fn remove_file(path: &Path) -> io::Result<()> {
    present(fs::remove_file(path)).map(|_| ())
}

fn numbered_path(path: &str, number: u32) -> String {
    match path.rsplit_once('/') {
        Some((folder, name)) => format!("{folder}/{}", files::numbered(name, number)),
        None => files::numbered(path, number),
    }
}

#[cfg(test)]
mod tests;
#[cfg(any(test, feature = "fuzzing"))]
pub mod trial;
