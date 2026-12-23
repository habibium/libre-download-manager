//! Decides which blocks to ask whom for.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use tokio::time::Instant;

use crate::bitfield::Bitfield;
use crate::metainfo::{BLOCK, Metainfo};
use crate::random;
use crate::turn::{Turn, Volunteer};

/// Rare pieces are looked for among this many, which keeps huge torrents cheap.
const CANDIDATES: usize = 4096;
/// At the very end the same block is asked for more than once, so that nobody slow holds up the rest.
const MAX_DUPLICATES: u8 = 3;
/// Those who were asked so long ago no longer count as duplicates.
const LATE: Duration = Duration::from_secs(10);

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
    Free,
    /// How many have been asked, and when the last one.
    Asked(u8, Instant),
    Here(PeerId),
}

#[derive(Debug)]
struct Active {
    blocks: Vec<BlockState>,
    free: u32,
    here: u32,
    /// Was wrong once, so a single user has to send all of it.
    turn: Option<Turn>,
}

/// Who has to send a wrong piece from now on.
#[derive(Debug, PartialEq, Eq)]
pub struct Passed {
    pub from: Option<PeerId>,
    pub to: PeerId,
    /// Something was there already, and must not be mixed with what comes now.
    pub has_data: bool,
}

/// Somebody to be asked for blocks.
#[derive(Clone, Copy)]
pub struct Candidate<'a> {
    pub id: PeerId,
    pub pieces: &'a Bitfield,
    /// Has none of the pieces that are not begun yet, as found out before.
    pub is_dry: bool,
}

pub struct Picker {
    availability: Vec<u16>,
    /// Missing, wanted, and not begun.
    wanted: Vec<u32>,
    position: HashMap<u32, usize>,
    active: BTreeMap<u32, Active>,
    /// Those of the active ones that have free blocks for everybody.
    open: BTreeSet<u32>,
    suspicious: BTreeSet<u32>,
}

impl Picker {
    pub fn new(meta: &Metainfo) -> Self {
        Self {
            availability: vec![0; meta.pieces() as usize],
            wanted: Vec::new(),
            position: HashMap::new(),
            active: BTreeMap::new(),
            open: BTreeSet::new(),
            suspicious: BTreeSet::new(),
        }
    }

    /// Starts over with what is missing. Forgets who was asked for what, and what is there of
    /// [`Self::suspicious`] pieces.
    pub fn want(&mut self, meta: &Metainfo, wanted: &Bitfield, partial: &[(u32, Bitfield)]) {
        self.open.clear();
        self.suspicious.retain(|piece| wanted.get(*piece));
        self.active.retain(|piece, _| self.suspicious.contains(piece));
        self.active.values_mut().for_each(Active::start_over);
        for (piece, blocks) in partial.iter().filter(|(piece, _)| wanted.get(*piece)) {
            if !self.suspicious.contains(piece) {
                let mut active = Active::new(meta.blocks(*piece));
                blocks.ones().for_each(|block| active.arrived(block, UNKNOWN));
                self.active.insert(*piece, active);
                self.open.insert(*piece);
            }
        }
        self.wanted = wanted.ones().filter(|piece| !self.active.contains_key(piece)).collect();
        self.position = self.wanted.iter().enumerate().map(|(index, &piece)| (piece, index)).collect();
    }

    /// Everything was asked for, so some blocks may be on their way twice.
    pub fn is_ending(&self) -> bool {
        self.wanted.is_empty()
    }

    /// Whether nobody was asked for a part of it yet.
    pub fn is_fresh(&self, piece: u32) -> bool {
        self.position.contains_key(&piece)
    }

    #[cfg(test)]
    fn is_wanted(&self, piece: u32) -> bool {
        self.position.contains_key(&piece) || self.active.contains_key(&piece)
    }

    pub fn peer_has(&mut self, piece: u32) {
        let count = &mut self.availability[piece as usize];
        *count = count.saturating_add(1);
    }

    pub fn peer_gone(&mut self, id: PeerId, pieces: &Bitfield) {
        self.forget_pieces(pieces);
        self.turns().for_each(|turn| turn.leave(id));
    }

    /// Our own limits held up what they have sent.
    pub fn excuse(&mut self, id: PeerId, time: Duration) {
        self.turns().filter(|turn| turn.is_of(id)).for_each(|turn| turn.excuse(time));
    }

    fn turns(&mut self) -> impl Iterator<Item = &mut Turn> {
        // Nearly always, none of a thousand pieces was wrong.
        let active = (!self.suspicious.is_empty()).then_some(&mut self.active);
        active.into_iter().flatten().filter_map(|(_, active)| active.turn.as_mut())
    }

    #[cfg(any(test, feature = "fuzzing"))]
    pub fn turns_of(&self, id: PeerId) -> u32 {
        let turns = self.suspicious.iter().filter_map(|piece| self.active.get(piece)?.turn.as_ref());
        turns.map(|turn| turn.turns(id) + u32::from(turn.is_of(id))).max().unwrap_or(0)
    }

    /// Pieces that were wrong and are not right yet.
    pub fn suspicious(&self) -> &BTreeSet<u32> {
        &self.suspicious
    }

    /// Whether they have not sent all of a piece yet that they have to send alone. The time for a
    /// second one would run while they are busy with the first.
    pub fn owes_a_piece(&self, id: PeerId) -> bool {
        let actives = self.suspicious.iter().filter_map(|piece| self.active.get(piece));
        actives.filter(|active| !active.is_full()).any(|active| active.is_turn_of(id))
    }

    /// Finds somebody else for a piece that was wrong, if it is time for that. Whoever had it before
    /// is not asked for it any more.
    pub fn pass_on<'a>(
        &mut self,
        piece: u32,
        volunteers: impl Iterator<Item = &'a Volunteer>,
        now: Instant,
    ) -> Option<Passed> {
        let active = self.active.get_mut(&piece)?;
        if active.is_full() {
            // It is being compared.
            return None;
        }
        let (here, blocks) = (active.here, active.blocks.len() as u32);
        let turn = active.turn.as_mut()?;
        let (from, to) = (turn.holder(), turn.next(volunteers, (here, blocks), now)?);
        turn.pass(to, here, now);
        active.clear();
        Some(Passed { from, to, has_data: here > 0 })
    }

    /// Somebody does not have these after all.
    pub fn forget_pieces(&mut self, pieces: &Bitfield) {
        for piece in pieces.ones() {
            let count = &mut self.availability[piece as usize];
            *count = count.saturating_sub(1);
        }
    }

    /// Up to `count` blocks for somebody. `asked` are those they were asked for before. Also returns
    /// whether they have nothing that is not begun yet.
    pub fn pick(
        &mut self,
        meta: &Metainfo,
        peer: Candidate<'_>,
        asked: impl Fn(Block) -> bool,
        count: usize,
        now: Instant,
    ) -> (Vec<Block>, bool) {
        let (mut picked, mut is_dry) = (Vec::new(), peer.is_dry);
        for &piece in self.suspicious.iter().filter(|piece| peer.pieces.get(**piece)) {
            if let Some(active) = self.active.get_mut(&piece).filter(|active| active.is_turn_of(peer.id)) {
                active.take(piece, count, now, &mut picked);
            }
        }
        let mut full = Vec::new();
        for &piece in &self.open {
            if picked.len() >= count {
                break;
            }
            let Some(active) = self.active.get_mut(&piece) else { continue };
            if peer.pieces.get(piece) {
                active.take(piece, count, now, &mut picked);
                if active.free == 0 {
                    full.push(piece);
                }
            }
        }
        while picked.len() < count && !is_dry {
            let Some(piece) = self.rarest(peer.pieces) else {
                is_dry = true;
                break;
            };
            self.remove_wanted(piece);
            let mut active = Active::new(meta.blocks(piece));
            active.take(piece, count, now, &mut picked);
            if active.free > 0 {
                self.open.insert(piece);
            }
            self.active.insert(piece, active);
        }
        full.iter().for_each(|piece| {
            self.open.remove(piece);
        });
        if picked.is_empty() && self.wanted.is_empty() {
            self.pick_again(peer, asked, count, now, &mut picked);
        }
        (picked, is_dry)
    }

    /// Everything that is missing was asked for already, as far as this one has it.
    fn pick_again(
        &mut self,
        peer: Candidate<'_>,
        asked: impl Fn(Block) -> bool,
        count: usize,
        now: Instant,
        picked: &mut Vec<Block>,
    ) {
        for (&piece, active) in &mut self.active {
            if !peer.pieces.get(piece) || active.turn.is_some() {
                continue;
            }
            for (index, state) in active.blocks.iter_mut().enumerate() {
                let block = Block { piece, index: index as u32 };
                let BlockState::Asked(times, since) = state else { continue };
                let is_late = now.saturating_duration_since(*since) >= LATE;
                if (*times < MAX_DUPLICATES || is_late) && !asked(block) {
                    (*times, *since) = (if is_late { 1 } else { *times + 1 }, now);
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

    /// Somebody will not send this after all.
    pub fn release(&mut self, block: Block, peer: PeerId) {
        let Some(active) = self.active.get_mut(&block.piece) else { return };
        // The turn is somebody else's by now, and so is the request.
        if active.turn.is_some() && !active.is_turn_of(peer) {
            return;
        }
        let state = &mut active.blocks[block.index as usize];
        match state {
            BlockState::Asked(times, _) if *times > 1 => *times -= 1,
            BlockState::Asked(..) => {
                *state = BlockState::Free;
                active.free += 1;
                if active.turn.is_none() {
                    self.open.insert(block.piece);
                }
            }
            BlockState::Free | BlockState::Here(_) => {}
        }
    }

    /// Whether the block is of any use.
    pub fn arrived(&mut self, block: Block, peer: PeerId, now: Instant) -> bool {
        let Some(active) = self.active.get_mut(&block.piece) else { return false };
        // Somebody else could spoil it, and nobody would know who it was.
        if active.turn.is_some() && !active.is_turn_of(peer) {
            return false;
        }
        if matches!(active.blocks[block.index as usize], BlockState::Here(_)) {
            return false;
        }
        if let Some(turn) = &mut active.turn {
            turn.delivers(now);
        }
        active.arrived(block.index, peer);
        if active.free == 0 {
            self.open.remove(&block.piece);
        }
        true
    }

    /// Returns who has sent which block.
    pub fn finished(&mut self, piece: u32) -> Vec<PeerId> {
        self.suspicious.remove(&piece);
        self.open.remove(&piece);
        self.active.remove(&piece).map(|active| active.senders()).unwrap_or_default()
    }

    /// Returns who has sent which block, and has to fetch all of them again.
    pub fn was_wrong(&mut self, piece: u32, now: Instant) -> Vec<PeerId> {
        let Some(active) = self.active.get_mut(&piece) else { return Vec::new() };
        let senders = active.senders();
        active.turn.get_or_insert_with(|| Turn::new(now));
        active.start_over();
        self.suspicious.insert(piece);
        self.open.remove(&piece);
        senders
    }
}

impl Active {
    fn new(blocks: u32) -> Self {
        Self { blocks: vec![BlockState::Free; blocks as usize], free: blocks, here: 0, turn: None }
    }

    /// With nothing of it.
    fn clear(&mut self) {
        self.blocks.fill(BlockState::Free);
        (self.free, self.here) = (self.blocks.len() as u32, 0);
    }

    fn start_over(&mut self) {
        self.clear();
        self.turn.iter_mut().for_each(Turn::end);
    }

    fn is_full(&self) -> bool {
        self.here == self.blocks.len() as u32
    }

    fn is_turn_of(&self, id: PeerId) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.is_of(id))
    }

    fn senders(&self) -> Vec<PeerId> {
        let sender = |state: &BlockState| match state {
            BlockState::Here(peer) => *peer,
            _ => UNKNOWN,
        };
        self.blocks.iter().map(sender).collect()
    }

    fn arrived(&mut self, block: u32, peer: PeerId) {
        let state = &mut self.blocks[block as usize];
        self.free -= u32::from(*state == BlockState::Free);
        self.here += u32::from(!matches!(state, BlockState::Here(_)));
        *state = BlockState::Here(peer);
    }

    fn take(&mut self, piece: u32, count: usize, now: Instant, picked: &mut Vec<Block>) {
        for (index, state) in self.blocks.iter_mut().enumerate() {
            if picked.len() >= count || self.free == 0 {
                return;
            }
            if *state == BlockState::Free {
                *state = BlockState::Asked(1, now);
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

    struct Bench {
        meta: Metainfo,
        picker: Picker,
        pieces: Bitfield,
        now: Instant,
    }

    /// Pieces of four blocks each.
    fn bench(pieces: u32) -> Bench {
        let content = Content::new(1, u64::from(pieces) * 64 * 1024);
        let meta = Metainfo::parse(&TestTorrent::file("a", content).content()).unwrap();
        let mut picker = Picker::new(&meta);
        let now = Instant::now();
        picker.want(&meta, &Bitfield::full(pieces), &[]);
        Bench { meta, picker, pieces: Bitfield::full(pieces), now }
    }

    impl Bench {
        fn pick(&mut self, id: PeerId, count: usize) -> Vec<Block> {
            self.pick_again(id, &[], count)
        }

        fn pick_again(&mut self, id: PeerId, asked: &[Block], count: usize) -> Vec<Block> {
            let peer = Candidate { id, pieces: &self.pieces, is_dry: false };
            self.picker.pick(&self.meta, peer, |block| asked.contains(&block), count, self.now).0
        }

        fn arrive(&mut self, block: Block, id: PeerId) -> bool {
            self.picker.arrived(block, id, self.now)
        }

        fn release(&mut self, blocks: &[Block], id: PeerId) {
            blocks.iter().for_each(|&block| self.picker.release(block, id));
        }

        /// Everything of the first piece.
        fn send_wrong(&mut self, id: PeerId) {
            for block in self.pick(id, 4) {
                assert!(self.arrive(block, id));
            }
            assert_eq!(self.picker.was_wrong(0, self.now), [id; 4]);
        }

        /// Of the first piece, if one of these may have it. Also returns whether something was there.
        fn pass_on(&mut self, ids: &[PeerId]) -> Option<(PeerId, bool)> {
            let rank = |id| (false, 0, std::cmp::Reverse(100 - id));
            let volunteer = |&id: &PeerId| Volunteer { id, rank: rank(id), since: self.now };
            let volunteers: Vec<_> = ids.iter().map(volunteer).collect();
            let passed = self.picker.pass_on(0, volunteers.iter(), self.now)?;
            Some((passed.to, passed.has_data))
        }

        fn wait(&mut self, seconds: u64) {
            self.now += Duration::from_secs(seconds);
        }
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
        let mut b = bench(5);
        for (piece, count) in [(0, 3), (1, 1), (2, 2), (3, 3), (4, 3)] {
            (0..count).for_each(|_| b.picker.peer_has(piece));
        }
        let first = b.pick(1, 3);
        assert_eq!(
            first.iter().map(|block| (block.piece, block.index)).collect::<Vec<_>>(),
            [(1, 0), (1, 1), (1, 2)]
        );
        assert_eq!(b.pick(2, 2), [Block { piece: 1, index: 3 }, Block { piece: 2, index: 0 }]);
        b.pieces = having(&[1], 5);
        assert!(b.pick(3, 4).is_empty());
    }

    #[test]
    fn released_blocks_are_asked_for_again() {
        let mut b = bench(1);
        let blocks = b.pick(1, 9);
        assert_eq!(blocks.len(), 4);
        assert!(b.arrive(blocks[0], 1) && !b.arrive(blocks[0], 2));
        b.release(&blocks[1..], 1);
        assert_eq!(b.pick(2, 9), blocks[1..]);
        blocks[1..].iter().for_each(|&block| assert!(b.arrive(block, 2)));
        assert_eq!(b.picker.finished(0), [1, 2, 2, 2]);
        assert!(b.picker.is_ending() && !b.picker.is_wanted(0));
    }

    #[test]
    fn the_last_blocks_are_asked_for_twice() {
        let mut b = bench(2);
        let blocks = b.pick(1, 8);
        assert_eq!(blocks.len(), 8);
        let again = b.pick(2, 3);
        assert_eq!(again.len(), 3);
        assert!(b.pick_again(1, &blocks, 8).is_empty());
        b.release(&again[..1], 2);
        assert!(b.arrive(again[0], 1), "the other request still counts");
    }

    #[test]
    fn silent_users_do_not_keep_the_last_block() {
        let mut b = bench(1);
        assert_eq!([1, 2, 3].map(|id| b.pick(id, 4).len()), [4; 3]);
        assert!(b.pick(4, 4).is_empty());
        b.wait(10);
        assert_eq!([4, 5, 6].map(|id| b.pick(id, 4).len()), [4; 3]);
        assert!(b.pick(7, 4).is_empty());
    }

    #[test]
    fn one_user_has_to_repeat_a_wrong_piece() {
        let mut b = bench(1);
        for (count, id) in [(2, 1), (2, 2)] {
            b.pick(id, count).into_iter().for_each(|block| assert!(b.arrive(block, id)));
        }
        assert_eq!(b.picker.was_wrong(0, b.now), [1, 1, 2, 2]);
        assert!(b.picker.is_wanted(0) && b.pick(3, 4).is_empty(), "it is nobody's turn yet");
        assert_eq!(b.pass_on(&[3, 4]), Some((3, false)));
        let blocks = b.pick(3, 2);
        assert_eq!(blocks.len(), 2);
        assert!(b.picker.owes_a_piece(3) && !b.picker.owes_a_piece(4));
        assert!(b.pick(4, 2).is_empty() && !b.arrive(blocks[0], 4), "nobody can spoil it");
        assert!(b.arrive(blocks[0], 3));
        b.release(&blocks[1..], 3);
        assert_eq!(b.pick(3, 4), (1..4).map(|index| Block { piece: 0, index }).collect::<Vec<_>>());
        assert!(b.picker.owes_a_piece(3));
        (1..4).for_each(|index| assert!(b.arrive(Block { piece: 0, index }, 3)));
        assert!(!b.picker.owes_a_piece(3));
        assert_eq!(b.pass_on(&[4]), None, "it is being compared");
        assert_eq!(b.picker.was_wrong(0, b.now), [3; 4]);
    }

    #[test]
    fn a_wrong_piece_is_never_put_together() {
        let mut b = bench(1);
        b.send_wrong(1);
        assert_eq!(b.pass_on(&[2]), Some((2, false)));
        let blocks = b.pick(2, 4);
        assert!(b.arrive(blocks[0], 2) && b.arrive(blocks[1], 2));
        b.wait(9);
        assert_eq!(b.pass_on(&[2, 3]), None);
        b.wait(6);
        assert_eq!(b.pass_on(&[2]), None, "nobody else is there");
        assert_eq!(b.pass_on(&[2, 3]), Some((3, true)));
        b.release(&blocks[2..], 2);
        assert!(!b.arrive(blocks[2], 2), "it is not theirs any more");
        assert_eq!(b.pick(3, 4), blocks);
        // Leaves without owing anything.
        blocks[..3].iter().for_each(|&block| assert!(b.arrive(block, 3)));
        b.release(&blocks[3..], 3);
        b.picker.peer_gone(3, &Bitfield::new(1));
        assert!(b.pick(4, 4).is_empty());
        assert_eq!(b.pass_on(&[4]), Some((4, true)));
        for block in b.pick(4, 4) {
            assert!(b.arrive(block, 4));
        }
        assert_eq!(b.picker.finished(0), [4; 4]);
        assert!(b.picker.suspicious().is_empty());
    }

    #[test]
    fn another_choice_does_not_make_a_wrong_piece_good() {
        let mut b = bench(2);
        b.picker.peer_has(1);
        b.send_wrong(1);
        assert_eq!(b.pass_on(&[2]), Some((2, false)));
        let blocks = b.pick(2, 2);
        assert!(b.arrive(blocks[0], 2));
        let mut there = Bitfield::new(4);
        there.set(0);
        b.picker.want(&b.meta, &Bitfield::full(2), &[(0, there.clone()), (1, there)]);
        assert!(!b.arrive(blocks[1], 2), "that was before");
        assert_eq!(b.pick(3, 9), (1..4).map(|index| Block { piece: 1, index }).collect::<Vec<_>>());
        assert_eq!(b.pass_on(&[3]), Some((3, false)));
        assert_eq!(b.pick(3, 9).len(), 4);
        // Not wanted for a while, so nobody has to send it alone any more.
        b.picker.want(&b.meta, &having(&[1], 2), &[]);
        assert!(b.picker.suspicious().is_empty());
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
            open: BTreeSet::new(),
            suspicious: BTreeSet::new(),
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
