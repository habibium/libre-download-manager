//! How many connections a server puts up with.

use std::time::Duration;

use tokio::time::Instant;

use crate::transport::TransportError;

/// Lowered when the server turns extra connections away. One more is tried from time to time, unless
/// the refusal was final.
pub(super) struct Quota {
    limit: usize,
    may_grow: bool,
    /// The limit was just raised to see what happens.
    is_probing: bool,
    refusals: u32,
    breaks: u32,
    pause: Option<Instant>,
    trouble: Option<TransportError>,
}

impl Quota {
    pub fn new(limit: usize, may_grow: bool) -> Self {
        Self { limit, may_grow, is_probing: false, refusals: 0, breaks: 0, pause: None, trouble: None }
    }

    /// Call before `limit` and `is_open`.
    pub fn refresh(&mut self, now: Instant, allowed: usize) {
        self.is_probing = false;
        if self.pause.is_some_and(|until| until <= now) {
            self.pause = None;
            if self.may_grow && self.limit < allowed {
                self.limit += 1;
                self.is_probing = true;
            }
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn is_open(&self) -> bool {
        self.pause.is_none()
    }

    pub fn is_probing(&self) -> bool {
        self.is_probing
    }

    pub fn wakes_at(&self) -> Option<Instant> {
        self.pause.filter(|_| self.may_grow || self.limit > 0)
    }

    /// Why no new connections are opened at the moment.
    pub fn trouble(&self) -> Option<&TransportError> {
        self.trouble.as_ref().filter(|_| self.pause.is_some())
    }

    pub fn last_trouble(&self) -> Option<&TransportError> {
        self.trouble.as_ref()
    }

    /// The server has let in one more connection than expected.
    pub fn accepted(&mut self, now: Instant, allowed: usize, backoff: Duration) {
        self.refusals = 0;
        if self.limit < allowed {
            self.pause.get_or_insert(now + backoff);
        }
    }

    /// `others` are the connections that are still there.
    pub fn failed(
        &mut self,
        now: Instant,
        others: usize,
        error: TransportError,
        crowded: bool,
        progressed: bool,
        backoff: impl Fn(u32) -> Duration,
    ) {
        if crowded || !error.transient {
            self.limit = others;
            self.may_grow &= error.transient;
        }
        // Connections that break together count once.
        let count = if crowded { &mut self.refusals } else { &mut self.breaks };
        if progressed {
            *count = 0;
        }
        if self.pause.is_none() || *count == 0 {
            *count += 1;
        }
        let mut wait = backoff(*count);
        if others == 0 {
            wait = wait.max(error.retry_after.unwrap_or_default());
        }
        let until = now + wait;
        self.pause = Some(self.pause.map_or(until, |other| other.max(until)));
        self.trouble = Some(error);
    }
}

impl Default for Quota {
    fn default() -> Self {
        Self::new(usize::MAX, true)
    }
}
