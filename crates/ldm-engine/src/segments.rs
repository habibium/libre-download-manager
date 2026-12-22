//! Which bytes of a file are done, and who fetches the rest.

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
const RATE_WINDOW_SECONDS: f64 = 0.5;

/// Marks the end of a file of unknown length.
pub(crate) const UNKNOWN_END: u64 = u64::MAX;

/// Finished up to `done`, still missing `done..end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Span {
    pub start: u64,
    pub done: u64,
    pub end: u64,
}

#[derive(Debug)]
struct Segment {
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

    fn take_over(&mut self) {
        let span = Span { start: self.start, done: self.written, end: self.end };
        *self = Self::new(span, true);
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

    /// Where another worker may take over, if that is worthwhile.
    fn split_point(&self) -> Option<u64> {
        let remaining = self.remaining();
        if !self.confirmed {
            return (remaining >= MIN_BLIND_SPLIT).then(|| self.claimed + remaining.div_ceil(2));
        }
        let stalled = !self.throttled && self.last_activity.elapsed().as_secs_f64() >= STALLED_SECONDS;
        if remaining > 0 && stalled {
            return Some(self.claimed);
        }
        let window = self.window_start.elapsed().as_secs_f64();
        let rate = if window > 2.0 * RATE_WINDOW_SECONDS {
            Some(self.window_bytes as f64 / window)
        } else {
            self.rate
        };
        let worthwhile = match rate {
            None => remaining >= MIN_BLIND_SPLIT,
            Some(rate) => remaining >= 2 * MIN_SPLIT && remaining as f64 >= rate * MIN_SECONDS_LEFT,
        };
        worthwhile.then(|| self.claimed + remaining.div_ceil(2))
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
}

impl Segments {
    pub fn from_spans(spans: &[Span]) -> Self {
        Self { list: spans.iter().map(|&span| Segment::new(span, false)).collect(), splittable: true }
    }

    /// One segment for the whole file, already owned by the caller as index 0.
    pub fn whole(end: u64, splittable: bool) -> Self {
        let mut segment = Segment::new(Span { start: 0, done: 0, end }, true);
        segment.confirmed = true;
        Self { list: vec![segment], splittable }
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

    /// Start, position, end and speed of every part that is being received.
    pub fn in_progress(&self) -> Vec<(u64, u64, u64, u64)> {
        let receiving = self.list.iter().filter(|s| s.owned && s.confirmed && s.remaining() > 0);
        receiving.map(|s| (s.start, s.claimed, s.end, s.rate.unwrap_or_default() as u64)).collect()
    }

    pub fn received(&self) -> u64 {
        self.list.iter().map(|s| s.claimed - s.start).sum()
    }

    pub fn is_complete(&self) -> bool {
        !self.list.is_empty() && self.list.iter().all(|s| s.written == s.end)
    }

    /// Hands out an abandoned segment, or the second half of the largest one.
    pub fn next(&mut self) -> Next {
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
            self.list[index].take_over();
            return Next::Segment(index);
        }
        if !self.splittable {
            return Next::Wait;
        }
        let split = self
            .list
            .iter()
            .enumerate()
            .filter_map(|(index, s)| s.split_point().map(|at| (index, at, s.end - at)))
            .max_by_key(|&(_, _, size)| size);
        let Some((victim, at, _)) = split else {
            return Next::Wait;
        };
        let end = std::mem::replace(&mut self.list[victim].end, at);
        self.list.push(Segment::new(Span { start: at, done: at, end }, true));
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
        (offset, accepted as usize)
    }

    pub fn set_throttled(&mut self, index: usize, throttled: bool) {
        if let Some(segment) = self.list.get_mut(index) {
            segment.throttled = throttled;
            segment.last_activity = Instant::now();
        }
    }

    pub fn wrote(&mut self, index: usize, bytes: usize) {
        if let Some(segment) = self.list.get_mut(index) {
            segment.written += bytes as u64;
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
        let second = segment(segments.next());
        assert_eq!(segments.range(0), (0, 8 * MIB));
        assert_eq!(segments.range(second), (8 * MIB, 16 * MIB));
        segments.claim(second, 2 * MIB as usize);
        let third = segment(segments.next());
        assert_eq!(segments.range(third), (4 * MIB, 8 * MIB));
    }

    #[tokio::test(start_paused = true)]
    async fn a_split_cuts_off_the_running_worker() {
        let mut segments = Segments::whole(2 * MIB, true);
        segments.next();
        assert_eq!(segments.claim(0, 5 * MIB as usize), (0, MIB as usize));
        assert_eq!(segments.claim(0, 10), (MIB, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn fast_segments_near_their_end_are_left_alone() {
        let mut segments = Segments::whole(10 * MIB, true);
        advance(Duration::from_secs(1)).await;
        segments.claim(0, 8 * MIB as usize);
        assert_eq!(segments.next(), Next::Wait);
    }

    #[tokio::test(start_paused = true)]
    async fn a_stalled_segment_is_taken_over_completely() {
        let mut segments = Segments::whole(10 * MIB, true);
        advance(Duration::from_secs(1)).await;
        segments.claim(0, 10 * MIB as usize - 1000);
        assert_eq!(segments.next(), Next::Wait);
        advance(Duration::from_secs(6)).await;
        let rescue = segment(segments.next());
        assert_eq!(segments.range(rescue), (10 * MIB - 1000, 10 * MIB));
        assert_eq!(segments.claim(0, 1000).1, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_speed_limit_is_not_a_stall() {
        let mut segments = Segments::whole(100_000, true);
        segments.claim(0, 10);
        segments.set_throttled(0, true);
        advance(Duration::from_secs(60)).await;
        assert_eq!(segments.next(), Next::Wait);
        segments.set_throttled(0, false);
        assert_eq!(segments.next(), Next::Wait);
    }

    #[tokio::test(start_paused = true)]
    async fn released_segments_forget_unwritten_bytes() {
        let mut segments = Segments::whole(10 * MIB, true);
        segments.claim(0, 5000);
        segments.wrote(0, 3000);
        segments.release(0);
        assert_eq!(segments.received(), 3000);
        assert_eq!(segments.next(), Next::Segment(0));
        assert_eq!(segments.range(0), (3000, 10 * MIB));
    }

    #[tokio::test(start_paused = true)]
    async fn spans_merge_finished_neighbours_and_survive_a_round_trip() {
        let mut segments = Segments::whole(4 * MIB, true);
        let second = segment(segments.next());
        segments.claim(0, 2 * MIB as usize);
        segments.wrote(0, 2 * MIB as usize);
        segments.claim(second, 100);
        segments.wrote(second, 100);
        let spans = segments.spans();
        assert_eq!(spans, [Span { start: 0, done: 2 * MIB + 100, end: 4 * MIB }]);
        let mut restored = Segments::from_spans(&spans);
        assert_eq!(restored.received(), 2 * MIB + 100);
        assert_eq!(restored.next(), Next::Segment(0));
    }

    #[tokio::test(start_paused = true)]
    async fn collapse_returns_everything_to_the_full_stream() {
        let mut segments = Segments::whole(8 * MIB, true);
        let second = segment(segments.next());
        segments.claim(0, 100);
        assert!(segments.collapse());
        assert_eq!(segments.range(0), (100, 8 * MIB));
        assert_eq!(segments.claim(second, 10), (0, 0));
        assert_eq!(segments.next(), Next::Wait);
    }

    #[tokio::test(start_paused = true)]
    async fn collapse_fails_once_the_full_stream_has_ended() {
        let mut segments = Segments::whole(2 * MIB, true);
        let second = segment(segments.next());
        segments.claim(0, 5 * MIB as usize);
        assert_eq!(segments.progress(0), Progress::Hold);
        segments.confirm(second);
        assert_eq!(segments.progress(0), Progress::Finished);
        assert!(!segments.collapse());
    }

    #[tokio::test(start_paused = true)]
    async fn collapse_needs_a_stream_of_the_whole_file() {
        let mut segments = Segments::from_spans(&[
            Span { start: 0, done: MIB, end: 4 * MIB },
            Span { start: 4 * MIB, done: 4 * MIB, end: 8 * MIB },
        ]);
        let first = segment(segments.next());
        segments.request(first);
        assert!(!segments.collapse());
    }

    #[tokio::test(start_paused = true)]
    async fn refused_segments_return_to_the_open_connection() {
        let mut segments = Segments::whole(16 * MIB, true);
        let second = segment(segments.next());
        assert_eq!(segments.request(second), (8 * MIB, 16 * MIB));
        let third = segment(segments.next());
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
        let second = segment(segments.next());
        segments.claim(second, 10);
        segments.wrote(second, 10);
        segments.release(second);
        assert_eq!(segments.range(0), (0, 2 * MIB));
        assert_eq!(segments.next(), Next::Segment(second));
    }

    #[tokio::test(start_paused = true)]
    async fn empty_and_finished_files() {
        let mut empty = Segments::whole(0, true);
        assert!(empty.is_complete());
        assert_eq!(empty.next(), Next::Finished);
        let mut unknown = Segments::whole(UNKNOWN_END, false);
        unknown.claim(0, 10);
        assert_eq!(unknown.end_reached(), 10);
        unknown.wrote(0, 10);
        assert!(unknown.is_complete());
    }
}
