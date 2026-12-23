//! Compares the complete file with its checksums.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ldm_types::DownloadState;
use tokio::time::{MissedTickBehavior, interval, sleep};

use super::{PROGRESS_INTERVAL, Transfer};
use crate::checksum::{Checksum, mismatch};
use crate::disk;
use crate::segments::Segments;
use crate::worker::{Fault, blocking, stopped};

/// Smaller files are read before anybody could follow the progress.
const MIN_SHOWN: u64 = 64 * 1024 * 1024;
const CHECKSUM_PATIENCE: Duration = Duration::from_secs(2);

impl Transfer {
    /// Fails with [`Fault::Mismatch`] if the file is not what it should be.
    pub(super) async fn check(&mut self) -> Result<(), Fault> {
        self.await_checksum().await?;
        self.scouts.tasks.shutdown().await;
        let (path, checksums) = self.handle.record(|record| (record.part_path(), record.checksums()));
        let Some(path) = path.filter(|_| !checksums.is_empty()) else { return Ok(()) };
        let is_large = self.shared.segments.lock().unwrap().received() >= MIN_SHOWN;
        if is_large {
            self.shared.checked.store(0, Ordering::Relaxed);
        }
        // Comparing takes a while and can be interrupted, and the state claims the whole file already.
        if let Some(file) = self.file.clone() {
            blocking(move || disk::sync_data(&file)).await?;
        }
        if is_large {
            let _ = self.handle.save().await;
        }
        self.handle.set_state(DownloadState::Checking, None);
        let result = self.compare(path, checksums, is_large).await;
        self.shared.checked.store(u64::MAX, Ordering::Relaxed);
        match result? {
            Some(checksum) => Err(Fault::Mismatch(checksum.algorithm)),
            None => {
                self.handle.record(|record| record.verified = true);
                Ok(())
            }
        }
    }

    /// GitHub may answer a moment after a small file is complete.
    async fn await_checksum(&mut self) -> Result<(), Fault> {
        let is_known =
            self.handle.record(|record| record.checksums().iter().any(|c| c.algorithm.is_strong()));
        if let Some(mut has_checksum) = self.scouts.has_checksum.take().filter(|_| !is_known) {
            tokio::select! {
                () = stopped(&mut self.stop) => return Err(Fault::Stopped),
                _ = has_checksum.wait_for(|known| *known) => {}
                () = sleep(CHECKSUM_PATIENCE) => {}
            }
        }
        Ok(())
    }

    async fn compare(
        &self,
        path: std::path::PathBuf,
        checksums: Vec<Checksum>,
        shows_progress: bool,
    ) -> Result<Option<Checksum>, Fault> {
        let (shared, cancelled) = (self.shared.clone(), Arc::new(AtomicBool::new(false)));
        let is_cancelled = cancelled.clone();
        let mut work = std::pin::pin!(blocking(move || {
            mismatch(&path, &checksums, |position| {
                if shows_progress {
                    shared.checked.store(position, Ordering::Relaxed);
                }
                !is_cancelled.load(Ordering::Relaxed)
            })
        }));
        let mut stop = self.stop.clone();
        let mut progress = interval(PROGRESS_INTERVAL);
        progress.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                result = &mut work => return result,
                () = stopped(&mut stop) => {
                    cancelled.store(true, Ordering::Relaxed);
                    // Nobody may touch the file before the reader is gone.
                    let _ = work.await;
                    return Err(Fault::Stopped);
                }
                _ = progress.tick(), if shows_progress => self.handle.emit(),
            }
        }
    }

    /// Leaves nothing that could be taken for the file; the next attempt starts from zero.
    pub(super) async fn throw_away(&mut self) {
        self.file = None;
        *self.shared.segments.lock().unwrap() = Segments::default();
        let part = self.handle.record(|record| {
            record.spans.clear();
            record.foreign.clear();
            record.verified = false;
            let path = record.part_path();
            record.part = None;
            path
        });
        // In this order, so that after a crash no state claims the damaged data.
        let _ = self.handle.save().await;
        if let Some(part) = part {
            let _ = blocking(move || std::fs::remove_file(part)).await;
        }
    }
}
