//! Speeds of the recent past, one sample per second.

use std::collections::VecDeque;

use ldm_types::HISTORY_SECONDS;
use tokio::time::Instant;

#[derive(Default)]
pub(crate) struct History {
    samples: VecDeque<u64>,
    last: Option<Instant>,
}

impl History {
    /// Seconds without a sample count as zero, because nobody measures while nothing runs.
    pub fn push(&mut self, now: Instant, speed: u64) {
        self.fill(now);
        self.samples.push_back(speed);
        self.trim();
        self.last = Some(now);
    }

    fn fill(&mut self, now: Instant) {
        let Some(last) = self.last else { return };
        let missed = (now - last).as_secs_f64().round() as usize;
        self.samples.extend(std::iter::repeat_n(0, missed.saturating_sub(1).min(HISTORY_SECONDS)));
    }

    fn trim(&mut self) {
        let excess = self.samples.len().saturating_sub(HISTORY_SECONDS);
        self.samples.drain(..excess);
    }

    pub fn samples(&self) -> Vec<u64> {
        self.samples.iter().copied().collect()
    }

    /// With zeros up to now, for a view of everything.
    pub fn until(&self, now: Instant) -> Vec<u64> {
        let missed = self.last.map_or(0, |last| (now - last).as_secs() as usize).min(HISTORY_SECONDS);
        let mut samples = self.samples();
        samples.extend(std::iter::repeat_n(0, missed));
        samples.split_off(samples.len().saturating_sub(HISTORY_SECONDS))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn pauses_are_zeros() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut history = History::default();
        assert!(history.until(start).is_empty());
        history.push(start, 5);
        history.push(at(1), 6);
        history.push(at(4), 7);
        assert_eq!(history.samples(), [5, 6, 0, 0, 7]);
        assert_eq!(history.until(at(6)), [5, 6, 0, 0, 7, 0, 0]);
        history.push(at(5000), 8);
        assert_eq!(history.samples().len(), HISTORY_SECONDS);
        assert_eq!(history.samples().last(), Some(&8));
        assert_eq!(history.until(at(9000)), [0; HISTORY_SECONDS]);
    }
}
