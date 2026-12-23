//! Whose turn it is to send a piece that was wrong before.
//!
//! One user at a time sends all of it, which shows who lies: whatever they have sent goes when it is
//! somebody else's turn. As long as one honest user stays, the piece is right after a limited number
//! of turns, however slow that user is and whatever the others do, because
//!
//! - every other turn goes to whoever has waited the longest, and
//! - with every turn, a user gets twice as much time as before.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::time::Duration;

use tokio::time::Instant;

use crate::picker::PeerId;
use crate::random;

/// Without a single block, in the first turn of a user.
const SILENCE: Duration = Duration::from_secs(10);
/// Longer than a connection waits for a block, so nobody needs more. Otherwise those who are silent
/// would get hours while the only honest user is busy with another piece.
const MAX_SILENCE: Duration = Duration::from_secs(160);
/// For the whole piece, this much more for every block.
const PER_BLOCK: Duration = Duration::from_millis(500);
const MAX_DOUBLINGS: u32 = 16;

#[derive(Debug, Clone)]
pub struct Turn {
    holder: Option<PeerId>,
    since: Instant,
    last_data: Instant,
    /// How much more time than usual, by chance. Many users send and pause in steps of ten seconds,
    /// and might never be ready at the moment when the turn passes.
    extra: f64,
    count: u32,
    /// Only of users who are still there.
    past: HashMap<PeerId, Past>,
}

/// What came of the turns of a user who did not finish the piece.
#[derive(Debug, Clone, Copy)]
struct Past {
    turns: u32,
    end: Instant,
    /// Blocks per second in the last one.
    pace: f64,
}

/// The lowest is the best: has been silent; has never sent anything good, or anything at all; speed.
pub type Rank = (bool, u8, Reverse<u64>);

/// Somebody who has the piece and would send it.
#[derive(Debug, Clone, Copy)]
pub struct Volunteer {
    pub id: PeerId,
    pub rank: Rank,
    /// With a connection.
    pub since: Instant,
}

impl Turn {
    pub fn new(now: Instant) -> Self {
        Self { holder: None, since: now, last_data: now, extra: 0.0, count: 0, past: HashMap::new() }
    }

    pub fn is_of(&self, id: PeerId) -> bool {
        self.holder == Some(id)
    }

    pub fn holder(&self) -> Option<PeerId> {
        self.holder
    }

    pub fn delivers(&mut self, now: Instant) {
        self.last_data = now;
    }

    /// Our own limits held them up for so long.
    pub fn excuse(&mut self, time: Duration) {
        self.since += time;
        self.last_data += time;
    }

    /// Everybody may try again, as nothing is there any more.
    pub fn end(&mut self) {
        self.holder = None;
    }

    pub fn leave(&mut self, id: PeerId) {
        self.past.remove(&id);
        if self.is_of(id) {
            self.holder = None;
        }
    }

    /// Who should take over from somebody who has sent `here` of `blocks`.
    pub fn next<'a>(
        &self,
        volunteers: impl Iterator<Item = &'a Volunteer>,
        (here, blocks): (u32, u32),
        now: Instant,
    ) -> Option<PeerId> {
        let first_time = SILENCE + PER_BLOCK * blocks;
        // For how long the piece would keep the holder busy, if only that speaks against them.
        let rest = match self.holder {
            None => f64::INFINITY,
            Some(holder) => {
                let doublings = 1 << self.turns(holder).min(MAX_DOUBLINGS);
                let elapsed = now.saturating_duration_since(self.since);
                let silence = now.saturating_duration_since(self.last_data);
                if silence >= (SILENCE * doublings).min(MAX_SILENCE).mul_f64(1.0 + self.extra) {
                    f64::INFINITY
                } else if elapsed >= (first_time * doublings).mul_f64(1.0 + self.extra) {
                    f64::from(blocks - here) / f64::from(here) * elapsed.as_secs_f64()
                } else {
                    return None;
                }
            }
        };
        let is_better = |volunteer: &&Volunteer| {
            let time = match self.past.get(&volunteer.id) {
                None => first_time.as_secs_f64(),
                Some(past) => f64::from(blocks) / past.pace,
            };
            rest == f64::INFINITY || time < rest
        };
        let others = volunteers.filter(|volunteer| !self.is_of(volunteer.id)).filter(is_better);
        let next = if self.count.is_multiple_of(2) {
            others.min_by_key(|volunteer| (self.turns(volunteer.id), volunteer.rank))
        } else {
            others
                .min_by_key(|volunteer| self.past.get(&volunteer.id).map_or(volunteer.since, |past| past.end))
        };
        next.map(|volunteer| volunteer.id)
    }

    pub fn pass(&mut self, to: PeerId, here: u32, now: Instant) {
        if let Some(holder) = self.holder {
            let elapsed = now.saturating_duration_since(self.since).as_secs_f64();
            let past = Past {
                turns: self.turns(holder) + 1,
                end: now,
                pace: if here == 0 { 0.0 } else { f64::from(here) / elapsed },
            };
            self.past.insert(holder, past);
        }
        (self.holder, self.since, self.last_data) = (Some(to), now, now);
        self.extra = random::below(500) as f64 / 1000.0;
        self.count += 1;
    }

    /// Without the one that goes on.
    pub fn turns(&self, id: PeerId) -> u32 {
        self.past.get(&id).map_or(0, |past| past.turns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCKS: u32 = 16;

    struct Bench {
        turn: Turn,
        volunteers: Vec<Volunteer>,
        now: Instant,
        here: u32,
    }

    /// The first one is the best and has been there for the shortest time.
    fn bench(count: u64) -> Bench {
        let now = Instant::now() + Duration::from_secs(1000);
        let volunteer = |id: u64| Volunteer {
            id,
            rank: (false, 0, Reverse(1000 - id)),
            since: now - Duration::from_secs(id),
        };
        Bench { turn: Turn::new(now), volunteers: (1..=count).map(volunteer).collect(), now, here: 0 }
    }

    impl Bench {
        /// Who gets the piece after so many seconds, in which the holder sends so many blocks.
        fn after(&mut self, seconds: u64, blocks: u32) -> Option<PeerId> {
            self.now += Duration::from_secs(seconds);
            self.here += blocks;
            if blocks > 0 {
                self.turn.delivers(self.now);
            }
            let next = self.turn.next(self.volunteers.iter(), (self.here, BLOCKS), self.now)?;
            self.turn.pass(next, self.here, self.now);
            self.turn.extra = 0.0;
            self.here = 0;
            Some(next)
        }
    }

    #[test]
    fn the_best_and_the_most_patient_take_turns() {
        let mut b = bench(4);
        assert_eq!(b.after(0, 0), Some(1));
        assert_eq!(b.after(9, 0), None);
        // Ten seconds without a block each. Whoever has had no turn yet comes first.
        assert_eq!([1, 10, 10].map(|seconds| b.after(seconds, 0)), [4, 2, 3].map(Some));
        // Then the first one has twice as much time.
        assert_eq!([10, 10, 10].map(|seconds| b.after(seconds, 0)), [Some(1), None, Some(4)]);
    }

    #[test]
    fn those_who_come_again_and_again_do_not_keep_others_waiting() {
        let mut b = bench(1);
        assert_eq!(b.after(0, 0), Some(1));
        let mut turns = Vec::new();
        for id in 100..200 {
            // A new user every time.
            b.volunteers.truncate(1);
            b.volunteers.push(Volunteer { id, rank: (false, 0, Reverse(9999)), since: b.now });
            turns.push(b.after(160, 0).unwrap());
        }
        assert_eq!(turns.iter().filter(|id| **id == 1).count(), 49);
    }

    #[test]
    fn nobody_starts_over_with_somebody_slower() {
        let mut b = bench(3);
        assert_eq!(b.after(0, 0), Some(1));
        // 18 seconds for a piece of 16 blocks, and those who are unknown get a chance.
        assert_eq!([b.after(9, 1), b.after(9, 1)], [None, Some(3)]);
        assert_eq!([b.after(9, 1), b.after(9, 1)], [None, Some(2)]);
        assert_eq!([b.after(9, 2), b.after(9, 2)], [None, None], "both others were slower");
        for _ in 0..5 {
            assert_eq!(b.after(9, 2), None);
        }
        assert_eq!(b.here, 14);
        assert!(b.after(10, 0).is_some(), "now it is silent");
    }

    #[test]
    fn somebody_who_is_nearly_done_may_finish() {
        let mut b = bench(2);
        assert_eq!(b.after(0, 0), Some(1));
        assert_eq!([b.after(9, 4), b.after(8, 4)], [None, None]);
        assert_eq!([b.after(9, 4), b.after(9, 3)], [None, None]);
        assert_eq!(b.after(10, 0), Some(2));
    }

    #[test]
    fn our_own_limits_are_no_silence() {
        let mut b = bench(2);
        assert_eq!(b.after(0, 0), Some(1));
        for _ in 0..100 {
            b.turn.excuse(Duration::from_secs(1));
            assert_eq!(b.after(1, 0), None);
        }
        b.turn.leave(1);
        assert_eq!(b.after(0, 0), Some(2));
    }
}
