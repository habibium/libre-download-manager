//! Which bytes of a file are done, and who fetches the rest.

use ldm_types::Connection;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

/// Smallest range worth a request of its own.
const MIN_SPLIT: u64 = 64 * 1024;
/// While the speed of a segment is unknown, only split it if it is larger than this.
const MIN_BLIND_SPLIT: u64 = 1024 * 1024;
/// A connection that will finish sooner than this is left alone.
const MIN_SECONDS_LEFT: f64 = 1.5;
/// A connection that has started sending and is silent for this long loses its whole remaining range.
const STALLED_SECONDS: f64 = 5.0;
/// The same if others went on receiving data, so that the network as a whole is fine.
const STALLED_ALONE_SECONDS: f64 = 2.0;
/// For how long they have to. Otherwise all fell silent together.
const ALONE_SECONDS: f64 = 0.2;
/// A server that has not even answered loses the range to another server after this time. Its own
/// connections wait, because some servers answer one request at a time.
const UNANSWERED_SECONDS: f64 = 4.0;
const MUCH_FASTER: f64 = 4.0;
/// When a segment is divided by speed, neither side gets less than this part of it.
const LEAST_PART: f64 = 0.1;
const RATE_WINDOW_SECONDS: f64 = 0.5;

/// More than there can be connections.
const MAX_SCANNED: usize = 64;

/// Marks the end of a file of unknown length.
pub(crate) const UNKNOWN_END: u64 = u64::MAX;

/// Finished up to `done`, still missing `done..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Span {
    pub start: u64,
    pub done: u64,
    pub end: u64,
}

/// Bytes on disk that came from a mirror instead of the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stretch {
    pub start: u64,
    pub end: u64,
    /// Never 0, which is the origin.
    pub source: usize,
}

/// Who asks for a segment.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Taker {
    pub source: usize,
    /// Bytes per second that it is expected to reach.
    pub speed: Option<f64>,
}

#[derive(Debug)]
struct Segment {
    source: usize,
    start: u64,
    /// On disk up to here.
    written: u64,
    /// Received up to here; the difference sits in the worker's buffer.
    claimed: u64,
    end: u64,
    owned: bool,
    rate: Option<f64>,
    window_start: Instant,
    window_bytes: u64,
    last_activity: Instant,
    /// Held back by a speed limit, not by the server.
    throttled: bool,
    /// How far the current response reaches. Beyond `end` after a split.
    stream_end: u64,
    /// The server has agreed to send this segment.
    confirmed: bool,
}

impl Segment {
    fn new(span: Span, owned: bool) -> Self {
        Self {
            source: 0,
            start: span.start,
            written: span.done,
            claimed: span.done,
            end: span.end,
            owned,
            rate: None,
            window_start: Instant::now(),
            window_bytes: 0,
            last_activity: Instant::now(),
            throttled: false,
            stream_end: span.end,
            confirmed: false,
        }
    }

    fn take_over(&mut self, source: usize) {
        let span = Span { start: self.start, done: self.written, end: self.end };
        *self = Self { source, ..Self::new(span, true) };
    }

    fn speed(&self) -> Option<f64> {
        if !self.confirmed {
            return None;
        }
        let window = self.window_start.elapsed().as_secs_f64();
        if window > 2.0 * RATE_WINDOW_SECONDS { Some(self.window_bytes as f64 / window) } else { self.rate }
    }

    fn silent_seconds(&self) -> f64 {
        if self.throttled { 0.0 } else { self.last_activity.elapsed().as_secs_f64() }
    }

    /// How long its owner still needs, with a guess for one that has just begun.
    fn seconds_left(&self, usual_speed: f64) -> f64 {
        self.remaining() as f64 / self.speed().unwrap_or(usual_speed).max(1.0)
    }

    fn remaining(&self) -> u64 {
        self.end - self.claimed
    }

    fn count(&mut self, bytes: u64) {
        self.window_bytes += bytes;
        self.last_activity = Instant::now();
        let seconds = self.window_start.elapsed().as_secs_f64();
        if seconds >= RATE_WINDOW_SECONDS {
            let rate = self.window_bytes as f64 / seconds;
            self.rate = Some(self.rate.map_or(rate, |old| (old + rate) / 2.0));
            self.window_start = Instant::now();
            self.window_bytes = 0;
        }
    }

    /// Where another worker may take over, if that is worthwhile. `last_arrival` is that of any data.
    fn split_point(&self, taker: Taker, last_arrival: Instant) -> Option<u64> {
        let remaining = self.remaining();
        let silent = self.silent_seconds();
        if !self.confirmed {
            if self.source != taker.source && silent >= UNANSWERED_SECONDS && remaining > 0 {
                return Some(self.claimed);
            }
            return (remaining >= MIN_BLIND_SPLIT).then(|| self.divide(taker));
        }
        let is_alone =
            last_arrival.saturating_duration_since(self.last_activity).as_secs_f64() >= ALONE_SECONDS;
        let patience = if is_alone { STALLED_ALONE_SECONDS } else { STALLED_SECONDS };
        if remaining > 0 && silent >= patience {
            return Some(self.claimed);
        }
        let Some(speed) = self.speed() else {
            return (remaining >= MIN_BLIND_SPLIT).then(|| self.divide(taker));
        };
        if (remaining as f64) < speed * MIN_SECONDS_LEFT {
            return None;
        }
        // Too little to divide goes to whoever is much faster, all of it.
        let is_outpaced = remaining > 0 && taker.speed.is_some_and(|other| other >= speed * MUCH_FASTER);
        match remaining >= 2 * MIN_SPLIT {
            true => Some(self.divide(taker)),
            false => is_outpaced.then_some(self.claimed),
        }
    }

    /// So that both sides end at the same time.
    fn divide(&self, taker: Taker) -> u64 {
        let remaining = self.remaining();
        let kept = match (self.speed(), taker.speed) {
            (Some(own), Some(other)) if own + other > 0.0 => {
                let part = (own / (own + other)).clamp(LEAST_PART, 1.0 - LEAST_PART);
                (remaining as f64 * part) as u64
            }
            _ => remaining.div_ceil(2),
        };
        self.claimed + kept.clamp(MIN_SPLIT.min(remaining / 2), remaining - MIN_SPLIT.min(remaining / 2))
    }
}

/// Sorts and joins finished spans with what follows them.
fn merge(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable_by_key(|span| (span.start, span.end));
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        match merged.last_mut() {
            Some(last) if last.done == last.end && last.end == span.start => {
                last.done = span.done;
                last.end = span.end;
            }
            _ => merged.push(span),
        }
    }
    merged
}

/// How complete each of `cells` equal stretches of a file is, in percent.
pub(crate) fn map(spans: &[Span], total: u64, cells: usize) -> Vec<u8> {
    let boundary = |cell: usize| (u128::from(total) * cell as u128 / cells as u128) as u64;
    let done = |start: u64, end: u64| -> u64 {
        spans.iter().map(|span| span.done.min(end).saturating_sub(span.start.max(start))).sum()
    };
    (0..cells)
        .map(|cell| {
            let (start, end) = (boundary(cell), boundary(cell + 1).max(boundary(cell) + 1).min(total));
            if start >= end {
                return if done(0, total) == total { 100 } else { 0 };
            }
            (u128::from(done(start, end)) * 100 / u128::from(end - start)) as u8
        })
        .collect()
}

/// The spans without what came from mirrors, for all of a file of this length.
pub(crate) fn without(foreign: &[Stretch], total: u64) -> Vec<Span> {
    let mut foreign = foreign.to_vec();
    foreign.sort_unstable_by_key(|stretch| stretch.start);
    let mut spans = Vec::new();
    let mut position = 0;
    for Stretch { start, end, .. } in foreign {
        if start > position {
            spans.push(Span { start: position, done: start, end: start });
        }
        if end > position.max(start) {
            spans.push(Span { start: start.max(position), done: start.max(position), end });
        }
        position = position.max(end);
    }
    if position < total {
        spans.push(Span { start: position, done: total, end: total });
    }
    merge(spans)
}

/// The spans after `start..end` has reached the disk by other means.
pub(crate) fn fill(spans: &[Span], start: u64, end: u64) -> Vec<Span> {
    let filled = spans.iter().flat_map(|&span| {
        let (from, to) = (start.max(span.done), end.min(span.end));
        if from >= to {
            [Some(span), None]
        } else if from == span.done {
            [Some(Span { done: to, ..span }), None]
        } else {
            [Some(Span { end: from, ..span }), Some(Span { start: from, done: to, end: span.end })]
        }
    });
    merge(filled.flatten().collect())
}

/// What the origin has sent, as far as it is on disk.
pub(crate) struct Own(Vec<(u64, u64)>);

impl Own {
    pub fn total(&self) -> u64 {
        self.0.iter().map(|(start, end)| end - start).sum()
    }

    /// How much there is from the very first byte on.
    pub fn length_at_start(&self) -> Option<u64> {
        self.0.iter().find(|(start, _)| *start == 0).map(|(_, end)| *end)
    }

    /// Up to `length` bytes at a random place.
    pub fn pick(&self, random: u64, length: u64) -> Option<(u64, u64)> {
        let mut offset = random.checked_rem(self.total())?;
        let &(start, end) = self.0.iter().find(|(start, end)| {
            let is_here = offset < end - start;
            offset -= if is_here { 0 } else { end - start };
            is_here
        })?;
        let from = (start + offset).min(end.saturating_sub(length)).max(start);
        Some((from, end.min(from + length)))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Fetch this segment, starting at `Segments::range`.
    Segment(usize),
    /// Everything left is in good hands; ask again soon.
    Wait,
    Finished,
}

/// How a worker goes on after it has received data.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    More,
    /// The rest was handed to another worker whose request is still
    /// unanswered. Keep the connection, the rest may come back.
    Hold,
    Finished,
}

#[derive(Debug, Default)]
pub(crate) struct Segments {
    /// Append-only while workers hold indices into it.
    list: Vec<Segment>,
    splittable: bool,
    foreign: Vec<Stretch>,
    last_arrival: Option<Instant>,
}

impl Segments {
    pub fn from_spans(spans: &[Span], foreign: &[Stretch]) -> Self {
        let list = spans.iter().map(|&span| Segment::new(span, false)).collect();
        Self { list, splittable: true, foreign: foreign.to_vec(), last_arrival: None }
    }

    /// One segment for the whole file, already owned by the caller as index 0.
    pub fn whole(end: u64, splittable: bool) -> Self {
        let mut segment = Segment::new(Span { start: 0, done: 0, end }, true);
        segment.confirmed = true;
        Self { list: vec![segment], splittable, ..Self::default() }
    }

    /// Everything on disk, with finished neighbours merged.
    pub fn spans(&self) -> Vec<Span> {
        let mut spans: Vec<Span> =
            self.list.iter().map(|s| Span { start: s.start, done: s.written, end: s.end }).collect();
        if spans.len() > 1 {
            spans.retain(|span| span.start < span.end);
        }
        merge(spans)
    }

    /// Every part that is being received.
    pub fn in_progress(&self) -> Vec<Connection> {
        let receiving = self.list.iter().filter(|s| s.owned && s.confirmed && s.remaining() > 0);
        receiving
            .map(|s| Connection {
                source: s.source as u32,
                start: s.start,
                position: s.claimed,
                end: s.end,
                speed: s.speed().unwrap_or_default() as u64,
            })
            .collect()
    }

    /// Where the bytes in `spans` came from, if not from the origin.
    pub fn foreign(&self) -> &[Stretch] {
        &self.foreign
    }

    pub fn own(&self) -> Own {
        let mut foreign = self.foreign.clone();
        foreign.sort_unstable_by_key(|stretch| stretch.start);
        let mut own = Vec::new();
        for segment in &self.list {
            let mut position = segment.start;
            for stretch in foreign.iter().filter(|s| s.end > segment.start && s.start < segment.written) {
                own.push((position, stretch.start.max(position)));
                position = position.max(stretch.end);
            }
            own.push((position, segment.written.max(position)));
        }
        own.retain(|(start, end)| start < end);
        Own(own)
    }

    pub fn missing(&self) -> u64 {
        self.list.iter().map(Segment::remaining).sum()
    }

    pub fn received(&self) -> u64 {
        self.list.iter().map(|s| s.claimed - s.start).sum()
    }

    pub fn is_complete(&self) -> bool {
        !self.list.is_empty() && self.list.iter().all(|s| s.written == s.end)
    }

    /// Hands out an abandoned segment, or a part of the one that would take longest.
    pub fn next(&mut self, taker: Taker) -> Next {
        if self.is_complete() {
            return Next::Finished;
        }
        let abandoned = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.owned && s.remaining() > 0)
            .min_by_key(|(_, s)| s.start)
            .map(|(index, _)| index);
        if let Some(index) = abandoned {
            self.list[index].take_over(taker.source);
            return Next::Segment(index);
        }
        if !self.splittable {
            return Next::Wait;
        }
        let receiving = self.list.iter().filter(|s| s.owned && s.confirmed && s.remaining() > 0);
        let speeds: Vec<f64> = receiving.filter_map(Segment::speed).collect();
        let usual_speed = speeds.iter().sum::<f64>() / speeds.len().max(1) as f64;
        let last_arrival = self.last_arrival.unwrap_or_else(Instant::now);
        let split = self
            .list
            .iter()
            .enumerate()
            .filter_map(|(index, s)| {
                Some((index, s.split_point(taker, last_arrival)?, s.seconds_left(usual_speed)))
            })
            .max_by(|(.., a), (.., b)| a.total_cmp(b));
        let Some((victim, at, _)) = split else {
            return Next::Wait;
        };
        let end = std::mem::replace(&mut self.list[victim].end, at);
        let rest = Segment::new(Span { start: at, done: at, end }, true);
        self.list.push(Segment { source: taker.source, ..rest });
        Next::Segment(self.list.len() - 1)
    }

    /// What is still missing of a segment, as `start..end`.
    pub fn range(&self, index: usize) -> (u64, u64) {
        self.list.get(index).map_or((0, 0), |s| (s.claimed, s.end))
    }

    /// The range to request for a segment.
    pub fn request(&mut self, index: usize) -> (u64, u64) {
        if let Some(segment) = self.list.get_mut(index) {
            segment.stream_end = segment.end;
            segment.confirmed = false;
            segment.last_activity = Instant::now();
        }
        self.range(index)
    }

    /// The server has answered the request for a segment with its data.
    pub fn confirm(&mut self, index: usize) {
        if let Some(segment) = self.list.get_mut(index) {
            segment.confirmed = true;
            segment.last_activity = Instant::now();
            segment.window_start = Instant::now();
        }
    }

    /// Gives up waiting for `Progress::Hold` to change.
    pub fn let_go(&mut self, index: usize) {
        if let Some(segment) = self.list.get_mut(index) {
            segment.stream_end = segment.end;
        }
    }

    pub fn progress(&mut self, index: usize) -> Progress {
        let Some(segment) = self.list.get(index) else {
            return Progress::Finished;
        };
        let end = segment.end;
        if segment.remaining() > 0 {
            return Progress::More;
        }
        let unanswered = |s: &Segment| s.owned && !s.confirmed && s.start == end;
        if segment.stream_end > end && self.list.iter().any(unanswered) {
            return Progress::Hold;
        }
        // From here on the segment must not grow again.
        self.list[index].stream_end = end;
        Progress::Finished
    }

    /// Accepts up to `bytes` received bytes. Returns the file offset and how
    /// many of them still belong to the segment, which may have been split.
    pub fn claim(&mut self, index: usize, bytes: usize) -> (u64, usize) {
        let Some(segment) = self.list.get_mut(index) else {
            return (0, 0);
        };
        let accepted = segment.remaining().min(bytes as u64);
        let offset = segment.claimed;
        segment.claimed += accepted;
        segment.count(accepted);
        if accepted > 0 {
            self.last_arrival = Some(Instant::now());
        }
        (offset, accepted as usize)
    }

    pub fn set_throttled(&mut self, index: usize, throttled: bool) {
        if let Some(segment) = self.list.get_mut(index) {
            segment.throttled = throttled;
            segment.last_activity = Instant::now();
        }
    }

    pub fn wrote(&mut self, index: usize, bytes: usize) {
        let Some(segment) = self.list.get_mut(index) else { return };
        let (start, source) = (segment.written, segment.source);
        segment.written += bytes as u64;
        if source != 0 && bytes > 0 {
            let end = segment.written;
            // Continues one of the last few, as many as there are connections.
            let known = self.foreign.iter_mut().rev();
            match known.take(MAX_SCANNED).find(|known| known.end == start && known.source == source) {
                Some(known) => known.end = end,
                None => self.foreign.push(Stretch { start, end, source }),
            }
        }
    }

    /// Gives a segment up. Bytes that never reached the disk are fetched again.
    pub fn release(&mut self, index: usize) {
        if let Some(segment) = self.list.get_mut(index) {
            segment.claimed = segment.written;
            segment.owned = false;
            self.give_back();
        }
    }

    /// Returns untouched segments to the connection they were split from, if
    /// it is still open. Links that work only once depend on this.
    fn give_back(&mut self) {
        let reunion = |list: &[Segment]| {
            list.iter().enumerate().find_map(|(index, rest)| {
                let untouched = !rest.owned && rest.claimed == rest.start && rest.remaining() > 0;
                let origin = list.iter().position(|s| {
                    untouched && s.owned && s.end == rest.start && s.start < s.end && s.stream_end >= rest.end
                });
                origin.map(|origin| (origin, index))
            })
        };
        while let Some((origin, index)) = reunion(&self.list) {
            let rest = &mut self.list[index];
            let end = std::mem::replace(&mut rest.end, rest.start);
            self.list[origin].end = end;
        }
    }

    /// The stream of unknown length in segment 0 has ended.
    pub fn end_reached(&mut self) -> u64 {
        let segment = &mut self.list[0];
        segment.end = segment.claimed;
        segment.end
    }

    /// The server turned out not to support ranges while segment 0 is still
    /// receiving the whole file: hand everything back to it. Fails if that
    /// stream has already ended.
    pub fn collapse(&mut self) -> bool {
        let end = self.list.iter().map(|s| s.end).max().unwrap_or(0);
        let Some(whole) = self.list.first_mut() else {
            return false;
        };
        if whole.start != 0 || !whole.owned || whole.stream_end < end {
            return false;
        }
        whole.end = end;
        self.list.truncate(1);
        self.splittable = false;
        true
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::advance;

    use super::*;

    const MIB: u64 = 1024 * 1024;

    fn segment(next: Next) -> usize {
        match next {
            Next::Segment(index) => index,
            other => panic!("expected a segment, got {other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn idle_workers_halve_the_largest_segment() {
        let mut segments = Segments::whole(16 * MIB, true);
        let second = segment(segments.next(Taker::default()));
        assert_eq!(segments.range(0), (0, 8 * MIB));
        assert_eq!(segments.range(second), (8 * MIB, 16 * MIB));
        segments.claim(second, 2 * MIB as usize);
        let third = segment(segments.next(Taker::default()));
        assert_eq!(segments.range(third), (4 * MIB, 8 * MIB));
    }

    #[tokio::test(start_paused = true)]
    async fn a_split_cuts_off_the_running_worker() {
        let mut segments = Segments::whole(2 * MIB, true);
        segments.next(Taker::default());
        assert_eq!(segments.claim(0, 5 * MIB as usize), (0, MIB as usize));
        assert_eq!(segments.claim(0, 10), (MIB, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn fast_segments_near_their_end_are_left_alone() {
        let mut segments = Segments::whole(10 * MIB, true);
        advance(Duration::from_secs(1)).await;
        segments.claim(0, 8 * MIB as usize);
        assert_eq!(segments.next(Taker::default()), Next::Wait);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stalled_segment_is_taken_over_completely() {
        let mut segments = Segments::whole(10 * MIB, true);
        advance(Duration::from_secs(1)).await;
        segments.claim(0, 10 * MIB as usize - 1000);
        assert_eq!(segments.next(Taker::default()), Next::Wait);
        advance(Duration::from_secs(6)).await;
        let rescue = segment(segments.next(Taker::default()));
        assert_eq!(segments.range(rescue), (10 * MIB - 1000, 10 * MIB));
        assert_eq!(segments.claim(0, 1000).1, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn silence_is_noticed_sooner_if_others_receive_data() {
        let mut segments = Segments::whole(10 * MIB, true);
        let second = segment(segments.next(Taker::default()));
        segments.confirm(second);
        segments.claim(second, 5 * MIB as usize - 1000);
        segments.claim(0, 5 * MIB as usize - 1000);
        advance(Duration::from_millis(300)).await;
        segments.claim(0, 1000);
        advance(Duration::from_millis(1600)).await;
        assert_eq!(segments.next(Taker::default()), Next::Wait);
        advance(Duration::from_millis(200)).await;
        let rescue = segment(segments.next(Taker::default()));
        assert_eq!(segments.range(rescue), (10 * MIB - 1000, 10 * MIB));
    }

    #[tokio::test(start_paused = true)]
    async fn connections_divide_a_segment_by_their_speed() {
        let mut segments = Segments::whole(100 * MIB, true);
        advance(Duration::from_secs(1)).await;
        segments.claim(0, 4 * MIB as usize);
        let taker = Taker { source: 1, speed: Some(12.0 * MIB as f64) };
        let second = segment(segments.next(taker));
        assert_eq!(segments.range(second), (28 * MIB, 100 * MIB));
        // One that has not begun yet is divided in two halves.
        let third = segment(segments.next(taker));
        assert_eq!(segments.range(third).1 - segments.range(third).0, 36 * MIB);
    }

    #[tokio::test(start_paused = true)]
    async fn another_server_takes_over_what_was_not_answered() {
        let mut segments = Segments::whole(2 * MIB, true);
        let mirror = Taker { source: 1, speed: None };
        let second = segment(segments.next(mirror));
        segments.request(second);
        segments.claim(0, MIB as usize - 1000);
        advance(Duration::from_secs(5)).await;
        assert_eq!(segments.next(mirror), Next::Segment(2), "halves of what is waiting");
        let whole = segment(segments.next(Taker::default()));
        assert_eq!(segments.range(whole).1 - segments.range(whole).0, MIB / 2);
    }

    #[tokio::test(start_paused = true)]
    async fn what_mirrors_have_sent_is_known_and_can_be_left_out() {
        let mut segments = Segments::whole(4 * MIB, true);
        let second = segment(segments.next(Taker { source: 2, speed: None }));
        for _ in 0..2 {
            for index in [0, second] {
                segments.claim(index, 1000);
                segments.wrote(index, 1000);
            }
        }
        let start = 2 * MIB;
        assert_eq!(segments.foreign(), [Stretch { start, end: start + 2000, source: 2 }]);
        segments.release(second);
        assert_eq!(segments.next(Taker::default()), Next::Segment(second));
        segments.claim(second, 1000);
        segments.wrote(second, 1000);
        assert_eq!(segments.foreign().len(), 1);
        let own = segments.own();
        assert_eq!(own.0, [(0, 2000), (start + 2000, start + 3000)]);
        assert_eq!(own.total(), 3000);
        assert_eq!(own.pick(0, 100), Some((0, 100)));
        assert_eq!(own.pick(1999, 100), Some((1900, 2000)));
        assert_eq!(own.pick(3000 + 2500, 5000), Some((start + 2000, start + 3000)));
        assert_eq!(Segments::default().own().pick(5, 5), None);

        assert_eq!(without(&[], 10), [Span { start: 0, done: 10, end: 10 }]);
        let stretch = |start, end| Stretch { start, end, source: 1 };
        assert_eq!(
            without(&[stretch(50, 60), stretch(0, 10), stretch(60, 70)], 100),
            [
                Span { start: 0, done: 0, end: 10 },
                Span { start: 10, done: 50, end: 60 },
                Span { start: 60, done: 60, end: 70 },
                Span { start: 70, done: 100, end: 100 },
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_speed_limit_is_not_a_stall() {
        let mut segments = Segments::whole(100_000, true);
        segments.claim(0, 10);
        segments.set_throttled(0, true);
        advance(Duration::from_secs(60)).await;
        assert_eq!(segments.next(Taker::default()), Next::Wait);
        segments.set_throttled(0, false);
        assert_eq!(segments.next(Taker::default()), Next::Wait);
    }

    #[tokio::test(start_paused = true)]
    async fn released_segments_forget_unwritten_bytes() {
        let mut segments = Segments::whole(10 * MIB, true);
        segments.claim(0, 5000);
        segments.wrote(0, 3000);
        segments.release(0);
        assert_eq!(segments.received(), 3000);
        assert_eq!(segments.next(Taker::default()), Next::Segment(0));
        assert_eq!(segments.range(0), (3000, 10 * MIB));
    }

    #[tokio::test(start_paused = true)]
    async fn spans_merge_finished_neighbours_and_survive_a_round_trip() {
        let mut segments = Segments::whole(4 * MIB, true);
        let second = segment(segments.next(Taker::default()));
        segments.claim(0, 2 * MIB as usize);
        segments.wrote(0, 2 * MIB as usize);
        segments.claim(second, 100);
        segments.wrote(second, 100);
        let spans = segments.spans();
        assert_eq!(spans, [Span { start: 0, done: 2 * MIB + 100, end: 4 * MIB }]);
        let mut restored = Segments::from_spans(&spans, &[]);
        assert_eq!(restored.received(), 2 * MIB + 100);
        assert_eq!(restored.next(Taker::default()), Next::Segment(0));
    }

    #[tokio::test(start_paused = true)]
    async fn collapse_returns_everything_to_the_full_stream() {
        let mut segments = Segments::whole(8 * MIB, true);
        let second = segment(segments.next(Taker::default()));
        segments.claim(0, 100);
        assert!(segments.collapse());
        assert_eq!(segments.range(0), (100, 8 * MIB));
        assert_eq!(segments.claim(second, 10), (0, 0));
        assert_eq!(segments.next(Taker::default()), Next::Wait);
    }

    #[tokio::test(start_paused = true)]
    async fn collapse_fails_once_the_full_stream_has_ended() {
        let mut segments = Segments::whole(2 * MIB, true);
        let second = segment(segments.next(Taker::default()));
        segments.claim(0, 5 * MIB as usize);
        assert_eq!(segments.progress(0), Progress::Hold);
        segments.confirm(second);
        assert_eq!(segments.progress(0), Progress::Finished);
        assert!(!segments.collapse());
    }

    #[tokio::test(start_paused = true)]
    async fn collapse_needs_a_stream_of_the_whole_file() {
        let mut segments = Segments::from_spans(
            &[
                Span { start: 0, done: MIB, end: 4 * MIB },
                Span { start: 4 * MIB, done: 4 * MIB, end: 8 * MIB },
            ],
            &[],
        );
        let first = segment(segments.next(Taker::default()));
        segments.request(first);
        assert!(!segments.collapse());
    }

    #[tokio::test(start_paused = true)]
    async fn refused_segments_return_to_the_open_connection() {
        let mut segments = Segments::whole(16 * MIB, true);
        let second = segment(segments.next(Taker::default()));
        assert_eq!(segments.request(second), (8 * MIB, 16 * MIB));
        let third = segment(segments.next(Taker::default()));
        assert_eq!(segments.request(third), (12 * MIB, 16 * MIB));
        // The first connection reaches its new end before the refusals arrive.
        segments.claim(0, 8 * MIB as usize);
        assert_eq!(segments.progress(0), Progress::Hold);
        segments.release(second);
        assert_eq!(segments.range(0), (8 * MIB, 12 * MIB));
        segments.release(third);
        assert_eq!(segments.range(0), (8 * MIB, 16 * MIB));
        assert_eq!(segments.progress(0), Progress::More);
        assert_eq!(segments.spans(), [Span { start: 0, done: 0, end: 16 * MIB }]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_segment_with_data_of_its_own_does_not_return() {
        let mut segments = Segments::whole(4 * MIB, true);
        let second = segment(segments.next(Taker::default()));
        segments.claim(second, 10);
        segments.wrote(second, 10);
        segments.release(second);
        assert_eq!(segments.range(0), (0, 2 * MIB));
        assert_eq!(segments.next(Taker::default()), Next::Segment(second));
    }

    #[tokio::test(start_paused = true)]
    async fn empty_and_finished_files() {
        let mut empty = Segments::whole(0, true);
        assert!(empty.is_complete());
        assert_eq!(empty.next(Taker::default()), Next::Finished);
        let mut unknown = Segments::whole(UNKNOWN_END, false);
        unknown.claim(0, 10);
        assert_eq!(unknown.end_reached(), 10);
        unknown.wrote(0, 10);
        assert!(unknown.is_complete());
    }
}
