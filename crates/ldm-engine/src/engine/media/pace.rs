//! yt-dlp reads its speed limit when it starts, and starting again costs the site another look at the
//! page. So a new limit of the user counts at once, and a new share of the common one only if it matters.

use std::time::Duration;

use tokio::time::Instant;

/// Until the shares follow the limit that they are parts of.
const SETTLING: Duration = Duration::from_millis(1500);
/// A promise to the others counts more than the chance to be faster.
const LESS_AFTER: Duration = Duration::from_secs(2);
const MORE_AFTER: Duration = Duration::from_secs(5);
const REST: Duration = Duration::from_secs(20);
const TOLERANCE: f64 = 0.25;

/// Of the download, of all downloads, and its share of that. `0` is unlimited.
type Limits = (u64, u64, u64);

pub(super) struct Pace {
    applied: u64,
    applied_at: Instant,
    known: (u64, u64),
    /// The user has changed something.
    changed_at: Option<Instant>,
    drifts_since: Option<Instant>,
}

impl Pace {
    pub fn new(limits: Limits) -> Self {
        Self {
            applied: Self::wanted(limits),
            applied_at: Instant::now(),
            known: (limits.0, limits.1),
            changed_at: None,
            drifts_since: None,
        }
    }

    pub fn wanted((own, common, share): Limits) -> u64 {
        let share = if common == 0 {
            0
        } else if share == 0 {
            common
        } else {
            share.min(common)
        };
        [own, share].into_iter().filter(|&limit| limit > 0).min().unwrap_or(0)
    }

    /// The limit to apply, if it is time for another one. Ask several times a second.
    pub fn follow(&mut self, limits: Limits, speed: u64) -> Option<u64> {
        let now = Instant::now();
        let wanted = Self::wanted(limits);
        if self.known != (limits.0, limits.1) {
            self.known = (limits.0, limits.1);
            self.changed_at = Some(now);
        }
        if let Some(changed_at) = self.changed_at {
            if now - changed_at < SETTLING {
                return None;
            }
            self.changed_at = None;
            return self.apply(wanted, now);
        }
        let is_close = (wanted as f64 - self.applied as f64).abs() <= self.applied as f64 * TOLERANCE;
        let is_less = wanted < self.applied;
        // Its server does not send as much anyway.
        if is_close || (is_less && speed <= wanted) {
            self.drifts_since = None;
            return None;
        }
        let since = *self.drifts_since.get_or_insert(now);
        let is_due = match is_less {
            true => now - since >= LESS_AFTER,
            false => now - since >= MORE_AFTER && now - self.applied_at >= REST,
        };
        is_due.then(|| self.apply(wanted, now)).flatten()
    }

    fn apply(&mut self, wanted: u64, now: Instant) -> Option<u64> {
        self.drifts_since = None;
        if wanted == self.applied {
            return None;
        }
        (self.applied, self.applied_at) = (wanted, now);
        Some(wanted)
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;

    /// Asks for `seconds`, and returns when which limit was applied.
    async fn watch(pace: &mut Pace, limits: Limits, seconds: u64) -> Vec<(u64, u64)> {
        let start = Instant::now();
        let mut applied = Vec::new();
        while start.elapsed() < Duration::from_secs(seconds) {
            applied.extend(pace.follow(limits, pace.applied).map(|limit| (start.elapsed().as_secs(), limit)));
            sleep(Duration::from_millis(300)).await;
        }
        applied
    }

    #[test]
    fn the_lowest_limit_counts() {
        assert_eq!(Pace::wanted((0, 0, 0)), 0);
        assert_eq!(Pace::wanted((500, 0, 9)), 500, "a share of nothing");
        assert_eq!(Pace::wanted((0, 900, 0)), 900, "not divided yet");
        assert_eq!(Pace::wanted((500, 900, 300)), 300);
    }

    #[tokio::test(start_paused = true)]
    async fn the_user_does_not_wait() {
        let mut pace = Pace::new((0, 0, 0));
        assert_eq!(watch(&mut pace, (100_000, 0, 0), 60).await, [(1, 100_000)]);
        assert_eq!(watch(&mut pace, (0, 0, 0), 60).await, [(1, 0)]);
        assert_eq!(watch(&mut pace, (0, 1_000_000, 500_000), 60).await, [(1, 500_000)]);
    }

    #[tokio::test(start_paused = true)]
    async fn small_and_short_changes_of_the_share_do_not_count() {
        let mut pace = Pace::new((0, 1_000_000, 500_000));
        assert!(watch(&mut pace, (0, 1_000_000, 420_000), 60).await.is_empty());
        assert!(watch(&mut pace, (0, 1_000_000, 100_000), 1).await.is_empty());
        assert!(watch(&mut pace, (0, 1_000_000, 500_000), 3).await.is_empty());
        assert_eq!(watch(&mut pace, (0, 1_000_000, 1_000_000), 60).await, [(5, 1_000_000)]);
        // Others need it now, but then it takes a while until there is more again.
        assert_eq!(watch(&mut pace, (0, 1_000_000, 500_000), 6).await, [(2, 500_000)]);
        assert_eq!(watch(&mut pace, (0, 1_000_000, 1_000_000), 60).await, [(16, 1_000_000)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_server_needs_no_lower_limit() {
        let mut pace = Pace::new((0, 1_000_000, 500_000));
        for _ in 0..100 {
            assert_eq!(pace.follow((0, 1_000_000, 200_000), 150_000), None);
            sleep(Duration::from_millis(300)).await;
        }
    }
}
