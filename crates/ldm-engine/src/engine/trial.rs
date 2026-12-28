//! A download that takes the engine down with it must not do so at every start.
//!
//! Every start is counted before anything happens, and forgotten when the download has ended in any way, has
//! run for a while, or has come further. What is still there at the next start did not come to an end.

use std::time::Duration;

use ldm_types::{DownloadId, DownloadState};

use super::{Entry, Handle, State};
use crate::segments::{Span, Stretch};
use crate::store::Record;

const MAX_STARTS: u8 = 3;
/// yt-dlp may take so long before it says anything about a page, compared to other downloads.
const PATIENCE_WITH_PAGES: u32 = 6;

/// In bytes. Whoever gains that much with every start is complete some day, whatever ends the engine.
const PROGRESS: u64 = 1024 * 1024;

const GIVEN_UP: &str =
    "the engine has ended unexpectedly three times while this download was starting. Resume it to try again";

impl Record {
    /// After loading. Call once it is clear what would go on.
    pub(super) fn give_up_after_crashes(&mut self) {
        if self.starts < MAX_STARTS {
            return;
        }
        self.starts = 0;
        match self.state {
            DownloadState::Queued => {
                (self.state, self.error) = (DownloadState::Paused, Some(GIVEN_UP.to_owned()));
            }
            DownloadState::Seeding => self.state = DownloadState::Completed,
            _ => {}
        }
    }

    /// The engine has ended while it was starting. That can also be the fault of others.
    fn is_suspect(&self) -> bool {
        self.starts > 0
    }
}

impl Entry {
    /// Nobody knows yet whether it takes the engine down.
    fn is_on_trial(&self, trial: Duration) -> bool {
        self.record.starts > 0 && self.live.as_ref().is_some_and(|live| live.active_time < trial)
    }

    fn has_stood_trial(&self, trial: Duration) -> bool {
        let is_reading = self.record.media.is_some() && self.record.state == DownloadState::Connecting;
        let trial = if is_reading { trial * PATIENCE_WITH_PAGES } else { trial };
        self.record.starts > 0 && self.live.as_ref().is_some_and(|live| live.active_time >= trial)
    }

    fn has_come_further(&self) -> bool {
        let before = self.live.as_ref().map(|live| live.saved_before);
        self.record.starts > 0 && before.is_some_and(|before| self.record.downloaded() >= before + PROGRESS)
    }
}

impl Handle {
    /// Notes what has reached the disk. The caller saves it.
    pub fn note_progress(&self, spans: Vec<Span>, foreign: Vec<Stretch>) {
        let mut state = self.inner.lock();
        let Some(entry) = state.downloads.get_mut(&self.id) else { return };
        (entry.record.spans, entry.record.foreign) = (spans, foreign);
        if entry.has_come_further() {
            entry.record.starts = 0;
            // Others may have waited for that.
            self.inner.start_queued(&mut state);
        }
    }
}

impl State {
    /// Suspects start one after the other, so that it turns out who it was. Without a crash there are none.
    pub(super) fn waits_for_trial(&self, record: &Record) -> bool {
        let on_trial = self.downloads.values().filter(|entry| entry.is_on_trial(self.trial));
        // The start was counted, so one that runs is a suspect from two on.
        on_trial.into_iter().any(|entry| record.is_suspect() || entry.record.starts > 1)
    }

    pub(super) fn has_suspects(&self) -> bool {
        self.downloads.values().any(|entry| entry.record.starts > 1 && entry.live.is_some())
    }

    /// Returns those that are not suspected any more.
    pub(super) fn end_trials(&mut self) -> Vec<DownloadId> {
        let trial = self.trial;
        let entries = self.downloads.values_mut().filter(|entry| entry.has_stood_trial(trial));
        entries
            .map(|entry| {
                entry.record.starts = 0;
                entry.record.id
            })
            .collect()
    }
}
