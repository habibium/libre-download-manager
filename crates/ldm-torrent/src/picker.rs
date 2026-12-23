//! Decides which blocks to ask whom for.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use tokio::time::Instant;

use crate::bitfield::Bitfield;
use crate::metainfo::{BLOCK, Metainfo};
use crate::random;

/// Rare pieces are looked for among this many, which keeps huge torrents cheap.
const CANDIDATES: usize = 4096;
/// At the very end the same block is asked for more than once, so that nobody slow holds up the rest.
const MAX_DUPLICATES: u8 = 3;
/// Those who were asked so long ago no longer count as duplicates.
const LATE: Duration = Duration::from_secs(10);
/// Whoever has a piece alone and sends nothing of it loses it to somebody else.
const TURN_SILENCE: Duration = Duration::from_secs(10);
/// The same if it takes too long as a whole, for every block.
const TURN_PER_BLOCK: Duration = Duration::from_millis(500);
/// Before the same user may try that piece again.
const TURN_PAUSE: Duration = Duration::from_secs(60);
/// Users who have sent something good get such a piece first.
const HEAD_START: Duration = Duration::from_secs(3);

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
    /// Was wrong once, so a single user has to send all of it. Then it is clear who lies.
    turn: Option<Turn>,
}

#[derive(Debug)]
struct Turn {
    holder: Option<PeerId>,
    /// When the holder got it, or when it became free.
    since: Instant,
    last_data: Instant,
    /// Had it without finishing it, and when they may try again.
    passed: Vec<(PeerId, Instant)>,
}

/// Somebody to be asked for blocks.
#[derive(Clone, Copy)]
pub struct Candidate<'a> {
    pub id: PeerId,
    pub pieces: &'a Bitfield,
    /// Has sent a part of a good piece.
    pub is_proven: bool,
    /// Has none of the pieces that are not begun yet, as found out before.
    pub is_dry: bool,
}

pub struct Picker {
    availability: Vec<u16>,
    /// Missing, wanted, and not begun.
    wanted: Vec<u32>,
    position: HashMap<u32, usize>,
    active: BTreeMap<u32, Active>,
    /// Those of the active ones that have free blocks.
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

    /// Starts over with what is missing. Forgets who was asked for what.
    pub fn want(&mut self, meta: &Metainfo, wanted: &Bitfield, partial: &[(u32, Bitfield)], now: Instant) {
        self.active.clear();
        self.open.clear();
        self.suspicious.retain(|piece| wanted.get(*piece));
        for &piece in &self.suspicious {
            self.active.insert(piece, Active::suspicious(meta.blocks(piece), now));
        }
        for (piece, blocks) in partial.iter().filter(|(piece, _)| wanted.get(*piece)) {
            let active = self.active.entry(*piece).or_insert_with(|| Active::new(meta.blocks(*piece)));
            blocks.ones().for_each(|block| active.arrived(block, UNKNOWN));
        }
        self.open.extend(self.active.iter().filter(|(_, active)| active.free > 0).map(|(&piece, _)| piece));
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

    pub fn peer_gone(&mut self, id: PeerId, pieces: &Bitfield, now: Instant) {
        self.forget_pieces(pieces);
        for piece in &self.suspicious {
            let turn = self.active.get_mut(piece).and_then(|active| active.turn.as_mut());
            if let Some(turn) = turn.filter(|turn| turn.holder == Some(id)) {
                (turn.holder, turn.since) = (None, now);
            }
        }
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
        let mut full = Vec::new();
        for &piece in &self.open {
            if picked.len() >= count {
                break;
            }
            let Some(active) = self.active.get_mut(&piece) else { continue };
            if peer.pieces.get(piece) && active.may_ask(peer, now) {
                active.take(piece, peer.id, count, now, &mut picked);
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
            active.take(piece, peer.id, count, now, &mut picked);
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
    pub fn release(&mut self, block: Block, peer: PeerId, now: Instant) {
        let Some(active) = self.active.get_mut(&block.piece) else { return };
        // The turn is somebody else's by now, and so is the request.
        if active.turn.as_ref().is_some_and(|turn| turn.holder != Some(peer)) {
            return;
        }
        let state = &mut active.blocks[block.index as usize];
        match state {
            BlockState::Asked(times, _) if *times > 1 => *times -= 1,
            BlockState::Asked(..) => {
                *state = BlockState::Free;
                active.free += 1;
                self.open.insert(block.piece);
            }
            BlockState::Free | BlockState::Here(_) => {}
        }
        if active.is_idle()
            && let Some(turn) = &mut active.turn
        {
            (turn.holder, turn.since) = (None, now);
        }
    }

    /// Whose turn takes too long, and for which piece.
    pub fn stalled(&self, now: Instant) -> Vec<(PeerId, u32)> {
        let stalled = self.suspicious.iter().filter_map(|&piece| {
            let active = self.active.get(&piece)?;
            let turn = active.turn.as_ref()?;
            let most = TURN_SILENCE + TURN_PER_BLOCK * active.blocks.len() as u32;
            let is_late = now.saturating_duration_since(turn.last_data) >= TURN_SILENCE
                || now.saturating_duration_since(turn.since) >= most;
            turn.holder.filter(|_| is_late).map(|holder| (holder, piece))
        });
        stalled.collect()
    }

    /// Ends the turn of whoever has this piece alone. Their requests for it no longer count.
    pub fn pass_on(&mut self, piece: u32, now: Instant) {
        let Some(active) = self.active.get_mut(&piece) else { return };
        let Some(turn) = &mut active.turn else { return };
        turn.passed.retain(|(_, until)| *until > now);
        turn.passed.extend(turn.holder.take().map(|holder| (holder, now + TURN_PAUSE)));
        turn.since = now;
        for state in active.blocks.iter_mut().filter(|state| matches!(state, BlockState::Asked(..))) {
            *state = BlockState::Free;
            active.free += 1;
        }
        if active.free > 0 {
            self.open.insert(piece);
        }
    }

    /// Whether the block is of any use.
    pub fn arrived(&mut self, block: Block, peer: PeerId, now: Instant) -> bool {
        let Some(active) = self.active.get_mut(&block.piece) else { return false };
        if let Some(turn) = &mut active.turn {
            // Somebody else could spoil it, and nobody would know who it was.
            if turn.holder != Some(peer) {
                return false;
            }
            turn.last_data = now;
        }
        if matches!(active.blocks[block.index as usize], BlockState::Here(_)) {
            return false;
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
        *active = Active::suspicious(senders.len() as u32, now);
        self.suspicious.insert(piece);
        self.open.insert(piece);
        senders
    }
}

impl Active {
    fn new(blocks: u32) -> Self {
        Self { blocks: vec![BlockState::Free; blocks as usize], free: blocks, here: 0, turn: None }
    }

    fn suspicious(blocks: u32, now: Instant) -> Self {
        let turn = Turn { holder: None, since: now, last_data: now, passed: Vec::new() };
        Self { turn: Some(turn), ..Self::new(blocks) }
    }

    fn may_ask(&self, peer: Candidate<'_>, now: Instant) -> bool {
        let Some(turn) = &self.turn else { return true };
        match turn.holder {
            Some(holder) => holder == peer.id,
            None => {
                let has_passed = turn.passed.iter().any(|(id, until)| *id == peer.id && *until > now);
                !has_passed && (peer.is_proven || now >= turn.since + HEAD_START)
            }
        }
    }

    /// Nobody is about to send anything.
    fn is_idle(&self) -> bool {
        self.free + self.here == self.blocks.len() as u32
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

    fn take(&mut self, piece: u32, peer: PeerId, count: usize, now: Instant, picked: &mut Vec<Block>) {
        if let Some(turn) = self.turn.as_mut().filter(|turn| turn.holder.is_none()) {
            (turn.holder, turn.since, turn.last_data) = (Some(peer), now, now);
        }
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
        picker.want(&meta, &Bitfield::full(pieces), &[], now);
        Bench { meta, picker, pieces: Bitfield::full(pieces), now }
    }

    impl Bench {
        fn pick(&mut self, id: PeerId, count: usize) -> Vec<Block> {
            self.pick_as(id, true, &[], count)
        }

        fn pick_as(&mut self, id: PeerId, is_proven: bool, asked: &[Block], count: usize) -> Vec<Block> {
            let peer = Candidate { id, pieces: &self.pieces, is_proven, is_dry: false };
            self.picker.pick(&self.meta, peer, |block| asked.contains(&block), count, self.now).0
        }

        fn arrive(&mut self, block: Block, id: PeerId) -> bool {
            self.picker.arrived(block, id, self.now)
        }

        fn release(&mut self, blocks: &[Block], id: PeerId) {
            blocks.iter().for_each(|&block| self.picker.release(block, id, self.now));
        }

        /// Everything of the first piece.
        fn send_wrong(&mut self, id: PeerId) {
            for block in self.pick(id, 4) {
                assert!(self.arrive(block, id));
            }
            assert_eq!(self.picker.was_wrong(0, self.now), [id; 4]);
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
        assert!(b.pick_as(1, true, &blocks, 8).is_empty());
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
        assert!(b.picker.is_wanted(0));
        let blocks = b.pick(3, 2);
        assert_eq!(blocks.len(), 2);
        assert!(b.pick(4, 2).is_empty() && !b.arrive(blocks[0], 4), "nobody can spoil it");
        b.release(&blocks, 3);
        b.pick(4, 4).into_iter().for_each(|block| assert!(b.arrive(block, 4)));
        assert_eq!(b.picker.was_wrong(0, b.now), [4; 4]);
    }

    #[test]
    fn a_wrong_piece_does_not_wait_for_somebody_who_has_left() {
        let mut b = bench(1);
        b.send_wrong(1);
        let blocks = b.pick(2, 4);
        assert!(b.arrive(blocks[0], 2) && b.pick(3, 4).is_empty());
        b.release(&blocks[1..], 2);
        let rest = b.pick(3, 4);
        assert_eq!(rest, blocks[1..]);
        assert!(b.pick(4, 4).is_empty(), "still one at a time");
        rest.iter().for_each(|&block| assert!(b.arrive(block, 3)));
        assert_eq!(b.picker.was_wrong(0, b.now), [2, 3, 3, 3], "either of them may have been wrong");
        // Leaves without owing anything.
        let first = b.pick(4, 1);
        assert!(b.arrive(first[0], 4) && b.pick(5, 4).is_empty());
        b.picker.peer_gone(4, &Bitfield::new(1), b.now);
        assert_eq!(b.pick(5, 4).len(), 3);
    }

    #[test]
    fn a_wrong_piece_does_not_wait_for_somebody_who_is_silent() {
        let mut b = bench(1);
        b.send_wrong(1);
        assert!(b.pick_as(2, false, &[], 4).is_empty(), "others have shown that they are good");
        b.wait(3);
        let kept = b.pick_as(2, false, &[], 4);
        assert_eq!((kept.len(), b.picker.stalled(b.now)), (4, vec![]));
        b.wait(10);
        assert_eq!(b.picker.stalled(b.now), [(2, 0)]);
        b.picker.pass_on(0, b.now);
        b.wait(5);
        assert!(b.pick(2, 4).is_empty(), "not the same one at once");
        let blocks = b.pick(3, 4);
        assert_eq!(blocks.len(), 4);
        b.release(&kept, 2);
        assert!(!b.arrive(kept[0], 2) && b.pick(4, 4).is_empty(), "it is not theirs any more");
        // One block every nine seconds is no silence, but too slow.
        b.wait(9);
        assert!(b.arrive(blocks[0], 3) && b.picker.stalled(b.now).is_empty());
        b.wait(9);
        assert_eq!(b.picker.stalled(b.now), [(3, 0)]);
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
