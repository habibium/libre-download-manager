//! What is on disk, and how it is saved.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;

use ldm_engine::types::MAP_CELLS;
use ldm_engine::{TorrentPlace, files};

use super::{Home, layout};
use crate::bencode::{self, Dictionary, Value};
use crate::bitfield::Bitfield;
use crate::metainfo::{BLOCK, Metainfo};
use crate::wire::{compact, compact_v4, compact_v6};

const VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Unfinished, or not even wanted.
    Open,
    /// Complete and at its final name.
    Done,
    /// Was done, but somebody has changed it since. It stays as it is.
    Foreign,
}

#[derive(Debug, Clone)]
pub struct FileState {
    pub name: String,
    pub part: String,
    pub selected: bool,
    pub status: Status,
    /// Bytes on disk.
    stored: u64,
    /// Pieces that it still lacks.
    missing: u32,
}

impl FileState {
    /// Holds its data itself. Otherwise what others need of it is among the leftovers.
    pub fn is_kept(&self) -> bool {
        match self.status {
            Status::Open => self.selected,
            Status::Done => true,
            Status::Foreign => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint {
    pub length: u64,
    /// Nanoseconds since 1970.
    pub modified: i64,
}

pub struct State {
    /// Complete, checked and readable.
    pub have: Bitfield,
    /// Blocks of unfinished pieces.
    pub partial: BTreeMap<u32, Bitfield>,
    pub files: Vec<FileState>,
    /// The pieces in the file with the leftovers, by position.
    pub spill: Vec<u32>,
    pub dirty: BTreeSet<Home>,
    pub is_changed: bool,
    /// Read from a saved state.
    pub is_known: bool,
    /// Users who had something the last time.
    pub peers: Vec<SocketAddr>,
    /// Empty if the last run did not end properly.
    pub fingerprints: HashMap<usize, Fingerprint>,
}

impl State {
    /// With the selection of the time when it was saved.
    pub fn load(meta: &Metainfo, place: &TorrentPlace) -> Self {
        let files = layout::names(meta, &place.name)
            .into_iter()
            .map(|name| FileState {
                part: files::part_name(&name),
                name,
                selected: true,
                status: Status::Open,
                stored: 0,
                missing: 0,
            })
            .collect();
        let mut state = Self {
            have: Bitfield::new(meta.pieces()),
            partial: BTreeMap::new(),
            files,
            spill: Vec::new(),
            dirty: BTreeSet::new(),
            is_changed: false,
            is_known: false,
            peers: Vec::new(),
            fingerprints: HashMap::new(),
        };
        let is_known = place.resume.as_deref().and_then(|resume| state.read(meta, resume)).is_some();
        if !is_known {
            state.have = Bitfield::new(meta.pieces());
            state.partial.clear();
            state.choose(meta, place.selected.as_deref());
        }
        state.is_known = is_known;
        state.recount(meta);
        state
    }

    fn read(&mut self, meta: &Metainfo, resume: &[u8]) -> Option<()> {
        let saved = bencode::parse(resume).filter(|saved| saved.integer("version") == Some(VERSION))?;
        self.have = Bitfield::from_bytes(saved.bytes("have")?, meta.pieces())?;
        let count = self.files.len() as u32;
        let set = |key: &str| Bitfield::from_bytes(saved.bytes(key)?, count);
        let (selected, done, foreign) = (set("selected")?, set("done")?, set("foreign")?);
        for (index, file) in self.files.iter_mut().enumerate() {
            let index = index as u32;
            file.selected = selected.get(index);
            file.status = match (done.get(index), foreign.get(index)) {
                (_, true) => Status::Foreign,
                (true, _) => Status::Done,
                _ => Status::Open,
            };
        }
        let number = |value: &Value| value.integer().and_then(|number| u32::try_from(number).ok());
        for entry in saved.list("partial")? {
            let [piece, blocks] = entry.list()? else { return None };
            let piece = number(piece).filter(|&piece| piece < meta.pieces())?;
            self.partial.insert(piece, Bitfield::from_bytes(blocks.bytes()?, meta.blocks(piece))?);
        }
        for entry in saved.list("names")? {
            let [index, name] = entry.list()? else { return None };
            self.files.get_mut(number(index)? as usize)?.name =
                String::from_utf8(name.bytes()?.to_vec()).ok()?;
        }
        self.spill = saved.list("spill")?.iter().map(number).collect::<Option<_>>()?;
        self.peers = compact_v4(saved.bytes("peers").unwrap_or_default());
        self.peers.extend(compact_v6(saved.bytes("peers6").unwrap_or_default()));
        for entry in saved.list("files").unwrap_or_default() {
            let [index, length, modified] = entry.list()? else { return None };
            let print = Fingerprint { length: length.integer()? as u64, modified: modified.integer()? };
            self.fingerprints.insert(number(index)? as usize, print);
        }
        Some(())
    }

    pub fn encode(&self, fingerprints: &[(usize, Fingerprint)]) -> Vec<u8> {
        let set = |is_in: fn(&FileState) -> bool| {
            let mut set = Bitfield::new(self.files.len() as u32);
            for (index, _) in self.files.iter().enumerate().filter(|(_, file)| is_in(file)) {
                set.set(index as u32);
            }
            set
        };
        let number = |number: usize| Value::Integer(number as i64);
        let selected = set(|file| file.selected);
        let done = set(|file| file.status == Status::Done);
        let foreign = set(|file| file.status == Status::Foreign);
        let partial = self
            .partial
            .iter()
            .map(|(&piece, blocks)| Value::List(vec![number(piece as usize), blocks.as_bytes().into()]));
        let renamed =
            self.files.iter().enumerate().filter(|(_, file)| files::part_name(&file.name) != file.part);
        let names = renamed.map(|(index, file)| Value::List(vec![number(index), file.name.as_str().into()]));
        let prints = fingerprints.iter().map(|(index, print)| {
            Value::List(vec![number(*index), (print.length as i64).into(), print.modified.into()])
        });
        let (v4, v6): (Vec<SocketAddr>, Vec<SocketAddr>) = self.peers.iter().partition(|peer| peer.is_ipv4());
        let (v4, v6) = (compact(&v4), compact(&v6));
        Dictionary::default()
            .with("version", VERSION)
            .with("peers", &v4[..])
            .with("peers6", &v6[..])
            .with("have", self.have.as_bytes())
            .with("selected", selected.as_bytes())
            .with("done", done.as_bytes())
            .with("foreign", foreign.as_bytes())
            .with("partial", Value::List(partial.collect()))
            .with("names", Value::List(names.collect()))
            .with("spill", Value::List(self.spill.iter().map(|&piece| number(piece as usize)).collect()))
            .with("files", Value::List(prints.collect()))
            .encode()
    }

    pub fn has_progress(&self) -> bool {
        self.have.count() > 0 || !self.partial.is_empty()
    }

    /// Changes the selection without moving any data.
    pub fn choose(&mut self, meta: &Metainfo, selected: Option<&[u32]>) {
        let (added, dropped) = self.compare_selection(meta, selected);
        added.into_iter().for_each(|index| self.files[index].selected = true);
        dropped.into_iter().for_each(|index| self.files[index].selected = false);
        self.recount(meta);
    }

    /// Unfinished files that are now selected, or are not any more.
    pub fn compare_selection(
        &mut self,
        meta: &Metainfo,
        selected: Option<&[u32]>,
    ) -> (Vec<usize>, Vec<usize>) {
        let chosen: Option<BTreeSet<u32>> = selected.map(|files| files.iter().copied().collect());
        let (mut added, mut dropped) = (Vec::new(), Vec::new());
        for (index, file) in self.files.iter_mut().enumerate() {
            let is_chosen = !meta.files[index].is_padding
                && chosen.as_ref().is_none_or(|chosen| chosen.contains(&(index as u32)));
            match (file.selected, is_chosen, file.status) {
                (false, true, Status::Open) => added.push(index),
                (true, false, Status::Open) => dropped.push(index),
                _ => file.selected = is_chosen,
            }
        }
        (added, dropped)
    }

    /// As if the whole file were there, to be checked.
    pub fn expect_all(&mut self, meta: &Metainfo, index: usize) {
        for piece in meta.pieces_of(&meta.files[index]) {
            self.have.set(piece);
        }
    }

    pub fn has_block(&self, piece: u32, block: u32) -> bool {
        self.have.get(piece) || self.partial.get(&piece).is_some_and(|blocks| blocks.get(block))
    }

    pub fn has_any(&self, piece: u32) -> bool {
        self.have.get(piece) || self.partial.contains_key(&piece)
    }

    /// Whether the piece has all of its blocks now.
    pub fn add_block(&mut self, meta: &Metainfo, piece: u32, block: u32) -> bool {
        let blocks = self.partial.entry(piece).or_insert_with(|| Bitfield::new(meta.blocks(piece)));
        let (is_new, is_full) = (blocks.set(block), blocks.is_full());
        self.is_changed = true;
        if is_new {
            let start = meta.piece_start(piece) + u64::from(block * BLOCK);
            for (index, length) in overlaps(meta, start, u64::from(meta.block_size(piece, block))) {
                if self.files[index].status == Status::Open {
                    self.files[index].stored += length;
                }
            }
        }
        is_full
    }

    pub fn finish_piece(&mut self, meta: &Metainfo, piece: u32) {
        self.partial.remove(&piece);
        self.is_changed = true;
        if self.have.set(piece) {
            for (index, _) in overlaps(meta, meta.piece_start(piece), u64::from(meta.piece_size(piece))) {
                self.files[index].missing = self.files[index].missing.saturating_sub(1);
            }
        }
    }

    pub fn forget_piece(&mut self, meta: &Metainfo, piece: u32) {
        let had_all = self.have.clear(piece);
        let blocks = self.partial.remove(&piece);
        let start = meta.piece_start(piece);
        let lost: Vec<(u64, u64)> = match blocks {
            _ if had_all => vec![(start, u64::from(meta.piece_size(piece)))],
            Some(blocks) => blocks
                .ones()
                .map(|block| (start + u64::from(block * BLOCK), u64::from(meta.block_size(piece, block))))
                .collect(),
            None => return,
        };
        self.is_changed = true;
        for (index, length) in lost.into_iter().flat_map(|(start, length)| overlaps(meta, start, length)) {
            let file = &mut self.files[index];
            if file.status == Status::Open {
                file.stored = file.stored.saturating_sub(length);
                file.missing += u32::from(had_all);
            }
        }
    }

    /// The pieces of a file that nobody else needs.
    pub fn forget_inside(&mut self, meta: &Metainfo, index: usize) {
        for piece in meta.pieces_of(&meta.files[index]) {
            if self.has_any(piece) && !self.is_needed(meta, piece) {
                self.have.clear(piece);
                self.partial.remove(&piece);
            }
        }
    }

    /// By a file that keeps its data.
    pub fn is_needed(&self, meta: &Metainfo, piece: u32) -> bool {
        overlaps(meta, meta.piece_start(piece), u64::from(meta.piece_size(piece)))
            .any(|(index, _)| self.files[index].is_kept())
    }

    /// By an unfinished file that is selected.
    pub fn is_wanted(&self, meta: &Metainfo, piece: u32) -> bool {
        overlaps(meta, meta.piece_start(piece), u64::from(meta.piece_size(piece)))
            .any(|(index, _)| self.files[index].selected && self.files[index].status == Status::Open)
    }

    pub fn wanted(&self, meta: &Metainfo) -> Bitfield {
        let mut wanted = Bitfield::new(meta.pieces());
        let open =
            self.files.iter().enumerate().filter(|(_, file)| file.selected && file.status == Status::Open);
        for (index, _) in open.filter(|(index, _)| !meta.files[*index].is_padding) {
            for piece in meta.pieces_of(&meta.files[index]).filter(|&piece| !self.have.get(piece)) {
                wanted.set(piece);
            }
        }
        wanted
    }

    /// Those whose last piece has arrived, but that do not have their final name yet.
    pub fn finished(&self, meta: &Metainfo) -> Vec<usize> {
        self.selected(meta)
            .filter(|(_, file)| file.status == Status::Open && file.missing == 0)
            .map(|(index, _)| index)
            .collect()
    }

    pub fn is_complete(&self, meta: &Metainfo) -> bool {
        self.selected(meta).all(|(_, file)| file.status != Status::Open)
    }

    fn selected<'a>(&'a self, meta: &'a Metainfo) -> impl Iterator<Item = (usize, &'a FileState)> {
        self.files.iter().enumerate().filter(|(index, file)| file.selected && !meta.files[*index].is_padding)
    }

    pub fn progress(&self, meta: &Metainfo) -> (u64, u64) {
        self.selected(meta).fold((0, 0), |(stored, total), (index, file)| {
            (stored + file.stored, total + meta.files[index].length)
        })
    }

    /// Per listed file.
    pub fn stored(&self, meta: &Metainfo) -> Vec<u64> {
        let listed = self.files.iter().zip(&meta.files).filter(|(_, file)| !file.is_padding);
        listed
            .map(|(file, _)| if file.selected || file.status != Status::Open { file.stored } else { 0 })
            .collect()
    }

    pub fn recount(&mut self, meta: &Metainfo) {
        (0..self.files.len()).for_each(|index| self.recount_file(meta, index));
    }

    pub fn recount_file(&mut self, meta: &Metainfo, index: usize) {
        let file = &meta.files[index];
        if self.files[index].status != Status::Open {
            (self.files[index].stored, self.files[index].missing) = (file.length, 0);
            return;
        }
        let (mut stored, mut missing) = (0, 0);
        for piece in meta.pieces_of(file) {
            let start = meta.piece_start(piece);
            let within = |from: u64, to: u64| to.min(file.end()).saturating_sub(from.max(file.start));
            if self.have.get(piece) {
                stored += within(start, start + u64::from(meta.piece_size(piece)));
                continue;
            }
            missing += 1;
            for block in self.partial.get(&piece).into_iter().flat_map(Bitfield::ones) {
                let from = start + u64::from(block * BLOCK);
                stored += within(from, from + u64::from(meta.block_size(piece, block)));
            }
        }
        (self.files[index].stored, self.files[index].missing) = (stored, missing);
    }

    /// Of the pieces that belong to selected files.
    pub fn map(&self, meta: &Metainfo) -> Vec<u8> {
        let mut selected = Bitfield::new(meta.pieces());
        let mut done = Bitfield::new(meta.pieces());
        for (index, file) in self.selected(meta) {
            for piece in meta.pieces_of(&meta.files[index]) {
                selected.set(piece);
                if file.status != Status::Open {
                    done.set(piece);
                }
            }
        }
        let share = |piece: u32| match self.partial.get(&piece) {
            _ if self.have.get(piece) => 1.0,
            Some(blocks) => f64::from(blocks.count()) / f64::from(blocks.len()),
            // Its other part may have been dropped with the unselected files.
            None if done.get(piece) => 1.0,
            None => 0.0,
        };
        let shares: Vec<f64> = selected.ones().map(share).collect();
        if shares.is_empty() {
            return vec![100; MAP_CELLS];
        }
        let width = shares.len() as f64 / MAP_CELLS as f64;
        (0..MAP_CELLS)
            .map(|cell| {
                let (from, to) = (cell as f64 * width, (cell + 1) as f64 * width);
                let pieces = from as usize..(to.ceil() as usize).min(shares.len());
                let part = |piece: usize| ((piece + 1) as f64).min(to) - (piece as f64).max(from);
                let filled: f64 = pieces.map(|piece| shares[piece] * part(piece).max(0.0)).sum();
                // Rounded down, because 100 stands for complete.
                (filled / width * 100.0 + 1e-6).clamp(0.0, 100.0) as u8
            })
            .collect()
    }
}

/// The files with data in a stretch of the torrent, and how much of it is theirs.
fn overlaps(meta: &Metainfo, start: u64, length: u64) -> impl Iterator<Item = (usize, u64)> {
    let end = start + length;
    meta.files_in(start, end)
        .filter(|(_, file)| !file.is_padding)
        .map(move |(index, file)| (index, end.min(file.end()) - start.max(file.start)))
}
