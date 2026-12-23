//! Decides which blocks to ask whom for.

use std::collections::{BTreeMap, HashMap};

use crate::bitfield::Bitfield;
use crate::metainfo::{BLOCK, Metainfo};
use crate::random;

/// Rare pieces are looked for among this many, which keeps huge torrents cheap.
const CANDIDATES: usize = 4096;
/// At the very end the same block is asked for more than once, so that nobody slow holds up the rest.
const MAX_DUPLICATES: u8 = 3;

pub type PeerId = u64;
/// Sent something before the last start.
pub const UNKNOWN: PeerId = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Block {
    pub piece: u32,
    pub index: u32,
}

impl Block {
    pub fn offset(self) -> u32 {
        self.index * BLOCK
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockState {
    /// How many have been asked.
    Asked(u8),
    Here,
}

#[derive(Debug)]
struct Active {
    blocks: Vec<BlockState>,
    /// Not asked for.
    free: u32,
    /// Who has sent a part.
    senders: Vec<PeerId>,
    /// Was wrong once, so a single peer has to send all of it. Then it is clear who lies.
    is_suspicious: bool,
}

pub struct Picker {
    availability: Vec<u16>,
    /// Missing, wanted, and not begun.
    wanted: Vec<u32>,
    position: HashMap<u32, usize>,
    active: BTreeMap<u32, Active>,
    suspicious: Vec<u32>,
}

impl Picker {
    pub fn new(meta: &Metainfo) -> Self {
        Self {
            availability: vec![0; meta.pieces() as usize],
            wanted: Vec::new(),
            position: HashMap::new(),
            active: BTreeMap::new(),
            suspicious: Vec::new(),
        }
    }

    /// Starts over with what is missing. Forgets who was asked for what.
    pub fn want(&mut self, meta: &Metainfo, wanted: &Bitfield, partial: &[(u32, Bitfield)]) {
        self.active.clear();
        for (piece, blocks) in partial.iter().filter(|(piece, _)| wanted.get(*piece)) {
            let mut active = Active::new(meta.blocks(*piece), false);
            active.senders.push(UNKNOWN);
            blocks.ones().for_each(|block| active.arrived(block));
            self.active.insert(*piece, active);
        }
        self.wanted = wanted.ones().filter(|piece| !self.active.contains_key(piece)).collect();
        self.position = self.wanted.iter().enumerate().map(|(index, &piece)| (piece, index)).collect();
    }

    /// Everything was asked for, so some blocks may be on their way twice.
    pub fn is_ending(&self) -> bool {
        self.wanted.is_empty()
    }

    #[cfg(test)]
    fn is_wanted(&self, piece: u32) -> bool {
        self.position.contains_key(&piece) || self.active.contains_key(&piece)
    }

    pub fn peer_has(&mut self, piece: u32) {
        let count = &mut self.availability[piece as usize];
        *count = count.saturating_add(1);
    }

    pub fn peer_gone(&mut self, pieces: &Bitfield) {
        for piece in pieces.ones() {
            let count = &mut self.availability[piece as usize];
            *count = count.saturating_sub(1);
        }
    }

    /// Up to `count` blocks for a peer that has `pieces`. `asked` are those it was asked for before.
    pub fn pick(
        &mut self,
        meta: &Metainfo,
        peer: PeerId,
        pieces: &Bitfield,
        asked: impl Fn(Block) -> bool,
        count: usize,
    ) -> Vec<Block> {
        let mut picked = Vec::new();
        for (&piece, active) in &mut self.active {
            if picked.len() >= count {
                break;
            }
            if active.free > 0 && pieces.get(piece) && active.may_ask(peer) {
                if active.is_suspicious && !active.senders.contains(&peer) {
                    active.senders.push(peer);
                }
                active.take(piece, count, &mut picked);
            }
        }
        while picked.len() < count {
            let Some(piece) = self.rarest(pieces) else { break };
            self.remove_wanted(piece);
            let is_suspicious = self.suspicious.contains(&piece);
            let mut active = Active::new(meta.blocks(piece), is_suspicious);
            if is_suspicious {
                active.senders.push(peer);
            }
            active.take(piece, count, &mut picked);
            self.active.insert(piece, active);
        }
        if picked.is_empty() && self.wanted.is_empty() {
            self.pick_again(pieces, peer, asked, count, &mut picked);
        }
        picked
    }

    /// Everything that is missing was asked for already.
    fn pick_again(
        &mut self,
        pieces: &Bitfield,
        peer: PeerId,
        asked: impl Fn(Block) -> bool,
        count: usize,
        picked: &mut Vec<Block>,
    ) {
        if self.active.values().any(|active| active.free > 0) {
            return;
        }
        for (&piece, active) in &mut self.active {
            if !pieces.get(piece) || !active.may_ask(peer) {
                continue;
            }
            for (index, state) in active.blocks.iter_mut().enumerate() {
                let block = Block { piece, index: index as u32 };
                if let BlockState::Asked(times) = state
                    && *times < MAX_DUPLICATES
                    && !asked(block)
                {
                    *times += 1;
                    picked.push(block);
                    if picked.len() >= count {
                        return;
                    }
                }
            }
        }
    }

    fn rarest(&self, pieces: &Bitfield) -> Option<u32> {
        let start = random::below(self.wanted.len());
        let candidates = self.wanted[start..].iter().chain(&self.wanted[..start]);
        candidates
            .copied()
            .filter(|&piece| pieces.get(piece))
            .take(CANDIDATES)
            .min_by_key(|&piece| self.availability[piece as usize])
    }

    fn remove_wanted(&mut self, piece: u32) {
        let Some(position) = self.position.remove(&piece) else { return };
        self.wanted.swap_remove(position);
        if let Some(&moved) = self.wanted.get(position) {
            self.position.insert(moved, position);
        }
    }

    /// A peer will not send this after all.
    pub fn release(&mut self, block: Block) {
        let Some(active) = self.active.get_mut(&block.piece) else { return };
        if let BlockState::Asked(times) = &mut active.blocks[block.index as usize]
            && *times > 0
        {
            *times -= 1;
            active.free += u32::from(*times == 0);
        }
        // Its chosen sender gave up or has left, so somebody else may finish it. Whoever that is
        // cannot be blamed for what is there already.
        if active.is_suspicious && active.is_idle() {
            let is_begun = active.blocks.contains(&BlockState::Here);
            active.senders = if is_begun { vec![UNKNOWN] } else { Vec::new() };
        }
    }

    /// Whether the block is of any use.
    pub fn arrived(&mut self, block: Block, peer: PeerId) -> bool {
        let Some(active) = self.active.get_mut(&block.piece) else { return false };
        if active.blocks[block.index as usize] == BlockState::Here {
            return false;
        }
        active.arrived(block.index);
        if !active.senders.contains(&peer) {
            active.senders.push(peer);
        }
        true
    }

    /// Returns who has sent it.
    pub fn finished(&mut self, piece: u32) -> Vec<PeerId> {
        self.suspicious.retain(|&other| other != piece);
        self.active.remove(&piece).map(|active| active.senders).unwrap_or_default()
    }

    /// Returns who has sent it, and has to fetch all of it again.
    pub fn was_wrong(&mut self, piece: u32) -> Vec<PeerId> {
        let senders = self.active.remove(&piece).map(|active| active.senders).unwrap_or_default();
        if !self.suspicious.contains(&piece) {
            self.suspicious.push(piece);
        }
        if !self.position.contains_key(&piece) {
            self.position.insert(piece, self.wanted.len());
            self.wanted.push(piece);
        }
        senders
    }
}

impl Active {
    fn new(blocks: u32, is_suspicious: bool) -> Self {
        Self {
            blocks: vec![BlockState::Asked(0); blocks as usize],
            free: blocks,
            senders: Vec::new(),
            is_suspicious,
        }
    }

    fn may_ask(&self, peer: PeerId) -> bool {
        !self.is_suspicious || self.senders.iter().all(|sender| [UNKNOWN, peer].contains(sender))
    }

    /// Nobody is about to send anything.
    fn is_idle(&self) -> bool {
        self.blocks.iter().all(|state| matches!(state, BlockState::Asked(0) | BlockState::Here))
    }

    fn arrived(&mut self, block: u32) {
        let state = &mut self.blocks[block as usize];
        self.free -= u32::from(*state == BlockState::Asked(0));
        *state = BlockState::Here;
    }

    fn take(&mut self, piece: u32, count: usize, picked: &mut Vec<Block>) {
        for (index, state) in self.blocks.iter_mut().enumerate() {
            if picked.len() >= count || self.free == 0 {
                return;
            }
            if *state == BlockState::Asked(0) {
                *state = BlockState::Asked(1);
                self.free -= 1;
                picked.push(Block { piece, index: index as u32 });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use ldm_testserver::Content;
    use ldm_testserver::torrent::TestTorrent;

    use super::*;

    fn picker(pieces: u32) -> (Metainfo, Picker) {
        let content = Content::new(1, u64::from(pieces) * 64 * 1024);
        let meta = Metainfo::parse(&TestTorrent::file("a", content).content()).unwrap();
        let mut picker = Picker::new(&meta);
        picker.want(&meta, &Bitfield::full(pieces), &[]);
        (meta, picker)
    }

    fn having(pieces: &[u32], length: u32) -> Bitfield {
        let mut have = Bitfield::new(length);
        pieces.iter().for_each(|&piece| {
            have.set(piece);
        });
        have
    }

    #[test]
    fn rare_pieces_come_first_and_begun_ones_before_them() {
        let (meta, mut picker) = picker(5);
        for (piece, count) in [(0, 3), (1, 1), (2, 2), (3, 3), (4, 3)] {
            (0..count).for_each(|_| picker.peer_has(piece));
        }
        let all = Bitfield::full(5);
        let first = picker.pick(&meta, 1, &all, |_| false, 3);
        assert_eq!(
            first.iter().map(|block| (block.piece, block.index)).collect::<Vec<_>>(),
            [(1, 0), (1, 1), (1, 2)]
        );
        let second = picker.pick(&meta, 2, &all, |_| false, 2);
        assert_eq!(second, [Block { piece: 1, index: 3 }, Block { piece: 2, index: 0 }]);
        assert!(picker.pick(&meta, 3, &having(&[1], 5), |_| false, 4).is_empty());
    }

    #[test]
    fn released_blocks_are_asked_for_again() {
        let (meta, mut picker) = picker(1);
        let all = Bitfield::full(1);
        let blocks = picker.pick(&meta, 1, &all, |_| false, 9);
        assert_eq!(blocks.len(), 4);
        assert!(picker.arrived(blocks[0], 1) && !picker.arrived(blocks[0], 2));
        blocks[1..].iter().for_each(|&block| picker.release(block));
        assert_eq!(picker.pick(&meta, 2, &all, |_| false, 9), blocks[1..]);
        blocks[1..].iter().for_each(|&block| assert!(picker.arrived(block, 2)));
        assert_eq!(picker.finished(0), [1, 2]);
        assert!(picker.is_ending() && !picker.is_wanted(0));
    }

    #[test]
    fn the_last_blocks_are_asked_for_twice() {
        let (meta, mut picker) = picker(2);
        let all = Bitfield::full(2);
        let blocks = picker.pick(&meta, 1, &all, |_| false, 8);
        assert_eq!(blocks.len(), 8);
        let again = picker.pick(&meta, 2, &all, |_| false, 3);
        assert_eq!(again.len(), 3);
        assert!(picker.pick(&meta, 1, &all, |block| blocks.contains(&block), 8).is_empty());
        picker.release(again[0]);
        assert!(picker.arrived(again[0], 1), "the other request still counts");
    }

    #[test]
    fn one_peer_has_to_repeat_a_wrong_piece() {
        let (meta, mut picker) = picker(1);
        let all = Bitfield::full(1);
        for (count, peer) in [(2, 1), (2, 2)] {
            let blocks = picker.pick(&meta, peer, &all, |_| false, count);
            blocks.iter().for_each(|&block| assert!(picker.arrived(block, peer)));
        }
        assert_eq!(picker.was_wrong(0), [1, 2]);
        assert!(picker.is_wanted(0));
        let blocks = picker.pick(&meta, 3, &all, |_| false, 2);
        assert_eq!(blocks.len(), 2);
        assert!(picker.pick(&meta, 4, &all, |_| false, 2).is_empty());
        blocks.iter().for_each(|&block| picker.release(block));
        assert_eq!(picker.pick(&meta, 4, &all, |_| false, 4).len(), 4);
        (0..4).for_each(|index| assert!(picker.arrived(Block { piece: 0, index }, 4)));
        assert_eq!(picker.was_wrong(0), [4]);
    }

    #[test]
    fn a_wrong_piece_does_not_wait_for_somebody_who_has_left() {
        let (meta, mut picker) = picker(1);
        let all = Bitfield::full(1);
        for block in picker.pick(&meta, 1, &all, |_| false, 4) {
            picker.arrived(block, 1);
        }
        assert_eq!(picker.was_wrong(0), [1]);
        let blocks = picker.pick(&meta, 2, &all, |_| false, 4);
        assert!(picker.arrived(blocks[0], 2));
        assert!(picker.pick(&meta, 3, &all, |_| false, 4).is_empty());
        blocks[1..].iter().for_each(|&block| picker.release(block));
        let rest = picker.pick(&meta, 3, &all, |_| false, 4);
        assert_eq!(rest, blocks[1..]);
        assert!(picker.pick(&meta, 4, &all, |_| false, 4).is_empty(), "still one at a time");
        rest.iter().for_each(|&block| assert!(picker.arrived(block, 3)));
        assert_eq!(picker.was_wrong(0), [UNKNOWN, 3], "either of them may have been wrong");
    }

    #[test]
    fn huge_torrents_are_no_problem() {
        let mut wanted = Bitfield::full(1_000_000);
        wanted.clear(5);
        let mut picker = Picker {
            availability: vec![1; 1_000_000],
            wanted: Vec::new(),
            position: HashMap::new(),
            active: BTreeMap::new(),
            suspicious: Vec::new(),
        };
        picker.wanted = wanted.ones().collect();
        picker.position = picker.wanted.iter().enumerate().map(|(index, &piece)| (piece, index)).collect();
        let started = std::time::Instant::now();
        for _ in 0..1000 {
            let piece = picker.rarest(&wanted).unwrap();
            picker.remove_wanted(piece);
        }
        assert!(started.elapsed().as_secs() < 5);
        assert_eq!(picker.wanted.len(), 999_999 - 1000);
    }
}
