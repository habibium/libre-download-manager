//! Finds out how many connections to a server are of use.
//!
//! The number doubles as long as the server gets faster by that. Some servers limit each connection,
//! others the client as a whole, and only a measurement can tell.

use std::time::Duration;

use tokio::time::Instant;

/// Long enough to even out the bursts of most servers.
const WINDOW: Duration = Duration::from_millis(900);
/// If connections come and go too quickly for a measurement.
const BLIND_AFTER: Duration = Duration::from_secs(4);
/// The least part of the possible gain that makes more connections worthwhile.
const WORTHWHILE: f64 = 0.15;
/// Until more connections are tried again. Doubles every time.
const PAUSE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy)]
struct Measurement {
    lanes: usize,
    speed: f64,
}

pub(super) struct Growth {
    level: usize,
    window: Option<(Instant, u64)>,
    latest: Option<Measurement>,
    /// Before the number was raised.
    baseline: Option<Measurement>,
    useless_until: Option<Instant>,
    failures: u32,
    undecided_since: Option<Instant>,
}

impl Growth {
    pub fn new(level: usize) -> Self {
        Self {
            level,
            window: None,
            latest: None,
            baseline: None,
            useless_until: None,
            failures: 0,
            undecided_since: None,
        }
    }

    /// The most connections that are of use, as far as anybody knows.
    pub fn level(&self) -> usize {
        self.level
    }

    /// Bytes per second of one connection, if there was a chance to measure it.
    pub fn speed_per_lane(&self) -> Option<f64> {
        self.latest.map(|latest| latest.speed / latest.lanes as f64)
    }

    /// Connections have come or gone, so what was measured so far is worth nothing.
    pub fn disturbed(&mut self) {
        self.window = None;
    }

    /// Call regularly while nothing else limits the speed. `is_complete` tells that all lanes have
    /// received something, and `bytes` is a running total.
    pub fn observe(&mut self, now: Instant, lanes: usize, is_complete: bool, bytes: u64, allowed: usize) {
        if lanes == 0 {
            return;
        }
        let undecided_since = *self.undecided_since.get_or_insert(now);
        if is_complete {
            let (start, before) = *self.window.get_or_insert((now, bytes));
            let elapsed = now - start;
            if elapsed >= WINDOW {
                self.window = Some((now, bytes));
                self.undecided_since = None;
                let speed = (bytes - before) as f64 / elapsed.as_secs_f64();
                self.decide(now, Measurement { lanes, speed }, allowed);
            }
        }
        if now - undecided_since >= BLIND_AFTER && self.useless_until.is_none() {
            self.undecided_since = Some(now);
            self.level = (self.level * 2).min(allowed.max(self.level));
        }
    }

    fn decide(&mut self, now: Instant, latest: Measurement, allowed: usize) {
        if let Some(baseline) = self.baseline.take().filter(|baseline| latest.lanes > baseline.lanes) {
            let possible = latest.lanes as f64 / baseline.lanes as f64 - 1.0;
            if latest.speed < baseline.speed * (1.0 + possible * WORTHWHILE) {
                self.level = baseline.lanes;
                self.latest = Some(baseline);
                self.useless_until = Some(now + PAUSE.saturating_mul(1 << self.failures.min(4)));
                self.failures += 1;
                return;
            }
            self.failures = 0;
        }
        self.latest = Some(latest);
        if self.useless_until.is_some_and(|until| now < until) {
            return;
        }
        self.useless_until = None;
        if latest.lanes >= self.level && self.level < allowed {
            self.baseline = Some(latest);
            self.level = (self.level * 2).min(allowed);
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::advance;

    use super::*;

    /// Runs for some seconds against a server, and returns the number of connections it ends up with.
    async fn settle(
        growth: &mut Growth,
        speed: impl Fn(usize) -> u64,
        allowed: usize,
        seconds: u64,
    ) -> usize {
        let mut bytes = 0;
        let mut lanes = growth.level();
        growth.disturbed();
        for _ in 0..seconds * 10 {
            advance(Duration::from_millis(100)).await;
            bytes += speed(lanes) / 10;
            growth.observe(Instant::now(), lanes, true, bytes, allowed);
            if lanes != growth.level() {
                lanes = growth.level();
                growth.disturbed();
            }
        }
        lanes
    }

    #[tokio::test(start_paused = true)]
    async fn grows_as_long_as_it_helps() {
        let per_connection = |lanes: usize| 1_000_000 * lanes as u64;
        assert_eq!(settle(&mut Growth::new(4), per_connection, 32, 6).await, 32);
        assert_eq!(settle(&mut Growth::new(4), per_connection, 6, 6).await, 6);
        let per_client = |_| 4_000_000;
        assert_eq!(settle(&mut Growth::new(4), per_client, 32, 6).await, 4);
        assert_eq!(settle(&mut Growth::new(2), |lanes| per_connection(lanes.min(8)), 32, 9).await, 8);
    }

    #[tokio::test(start_paused = true)]
    async fn tries_again_after_a_while() {
        let mut growth = Growth::new(4);
        assert_eq!(settle(&mut growth, |_| 4_000_000, 8, 10).await, 4);
        assert_eq!(settle(&mut growth, |lanes| 1_000_000 * lanes as u64, 8, 60).await, 8);
    }

    #[tokio::test(start_paused = true)]
    async fn grows_without_a_measurement() {
        let mut growth = Growth::new(4);
        for _ in 0..50 {
            advance(Duration::from_millis(100)).await;
            growth.observe(Instant::now(), 4, false, 0, 32);
        }
        assert_eq!(growth.level(), 8);
    }
}
