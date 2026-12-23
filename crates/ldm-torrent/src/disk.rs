//! Writes what arrives, and saves the state every few seconds.

use std::collections::HashSet;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ldm_engine::TorrentHost;
use tokio::sync::{OwnedSemaphorePermit, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep_until};

use crate::metainfo::Metainfo;
use crate::picker::Block;
use crate::storage::{Storage, Written};

const SAVE_INTERVAL: Duration = Duration::from_secs(2);
const MAX_BATCH: usize = 64;

pub enum Job {
    /// The permit bounds how much waits here.
    Write {
        block: Block,
        data: Vec<u8>,
        permit: OwnedSemaphorePermit,
    },
    /// Everything that is there of an unfinished piece, since somebody else sends all of it again.
    Drop(u32),
    Select(Vec<u32>),
}

#[derive(Debug)]
pub enum Done {
    Piece {
        piece: u32,
        is_good: bool,
        /// Of its blocks, unless the piece was good from the beginning.
        digests: Vec<u64>,
    },
    /// Pieces may have come or gone.
    Changed,
    /// Finished files have their names now.
    Saved,
    Failed(io::Error),
}

pub struct Disk {
    jobs: mpsc::UnboundedSender<Job>,
    task: JoinHandle<io::Result<()>>,
}

impl Disk {
    pub fn start(
        meta: Arc<Metainfo>,
        storage: Arc<Storage>,
        host: Arc<dyn TorrentHost>,
    ) -> (Self, mpsc::UnboundedReceiver<Done>) {
        let (jobs, receiver) = mpsc::unbounded_channel();
        let (done, results) = mpsc::unbounded_channel();
        let writer = Writer { meta, storage, host, done, wrong: Arc::default() };
        (Self { jobs, task: tokio::spawn(writer.run(receiver)) }, results)
    }

    /// One whose work somebody else does.
    #[cfg(any(test, feature = "fuzzing"))]
    pub fn idle() -> (Self, mpsc::UnboundedReceiver<Job>) {
        let (jobs, receiver) = mpsc::unbounded_channel();
        (Self { jobs, task: tokio::spawn(async { Ok(()) }) }, receiver)
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    /// Finishes everything that was sent and saves the state for the last time.
    pub async fn finish(self) -> io::Result<()> {
        drop(self.jobs);
        self.task.await.unwrap_or_else(|_| Err(io::Error::other("internal error while writing")))
    }
}

/// When it has begun, and what will come of it.
type Saving = (Instant, JoinHandle<io::Result<()>>);

struct Writer {
    meta: Arc<Metainfo>,
    storage: Arc<Storage>,
    host: Arc<dyn TorrentHost>,
    done: mpsc::UnboundedSender<Done>,
    /// Pieces that were wrong before.
    wrong: Arc<Mutex<HashSet<u32>>>,
}

impl Writer {
    async fn run(self, mut jobs: mpsc::UnboundedReceiver<Job>) -> io::Result<()> {
        // Finished files may have been found missing. If the state did not know before their partial
        // ones are created, nobody would ever delete those after a crash.
        let (storage, host) = (self.storage.clone(), self.host.clone());
        let begun = blocking(move || storage.save(&*host)).await;
        let mut saving = None;
        let result = match begun {
            Ok(()) => self.work(&mut jobs, &mut saving).await,
            error => error,
        };
        let result = match saving {
            Some((_, task)) => result
                .and(task.await.unwrap_or_else(|_| Err(io::Error::other("internal error while saving")))),
            None => result,
        };
        let result = match result {
            Ok(()) => Ok(()),
            Err(error) => {
                let copy = io::Error::new(error.kind(), error.to_string());
                let _ = self.done.send(Done::Failed(error));
                // Until `finish`, the torrent may still add something to the state.
                while jobs.recv().await.is_some() {}
                Err(copy)
            }
        };
        let (storage, host) = (self.storage.clone(), self.host.clone());
        let is_sound = result.is_ok();
        let closed = blocking(move || storage.close_all(&*host, is_sound)).await;
        result.and(closed)
    }

    /// Until there are no more jobs.
    async fn work(
        &self,
        jobs: &mut mpsc::UnboundedReceiver<Job>,
        saving: &mut Option<Saving>,
    ) -> io::Result<()> {
        let _ = self.done.send(Done::Saved);
        let mut next_save = None;
        let mut earliest = Instant::now();
        loop {
            tokio::select! {
                job = jobs.recv() => {
                    let Some(job) = job else { return Ok(()) };
                    let mut batch = vec![job];
                    while batch.len() < MAX_BATCH && let Ok(job) = jobs.try_recv() {
                        batch.push(job);
                    }
                    self.process(batch).await?;
                    let is_urgent = self.storage.has_finished_files();
                    next_save.get_or_insert(earliest);
                    if is_urgent {
                        next_save = Some(Instant::now());
                    }
                }
                () = sleep_until(next_save.unwrap_or(earliest)), if saving.is_none() && next_save.is_some() => {
                    next_save = None;
                    let (storage, host) = (self.storage.clone(), self.host.clone());
                    let task = tokio::task::spawn_blocking(move || storage.save(&*host));
                    *saving = Some((Instant::now(), task));
                }
                (started, result) = saved(saving), if saving.is_some() => {
                    *saving = None;
                    // Do not keep a slow disk busy with syncing.
                    earliest = Instant::now() + SAVE_INTERVAL.max(started.elapsed() * 5);
                    result?;
                    let _ = self.done.send(Done::Saved);
                }
            }
        }
    }

    async fn process(&self, batch: Vec<Job>) -> io::Result<()> {
        let (meta, storage, done) = (self.meta.clone(), self.storage.clone(), self.done.clone());
        let (host, wrong) = (self.host.clone(), self.wrong.clone());
        blocking(move || {
            for job in batch {
                match job {
                    Job::Write { block, data, permit } => {
                        debug_assert_eq!(data.len(), meta.block_size(block.piece, block.index) as usize);
                        let written = storage.write_block(block.piece, block.index, &data)?;
                        drop(permit);
                        if written == Written::Spoiled {
                            storage.save(&*host)?;
                            let _ = done.send(Done::Changed);
                        } else if written != Written::More {
                            let (piece, is_good) = (block.piece, written == Written::Good);
                            let mut wrong = wrong.lock().unwrap();
                            let was_wrong = if is_good { wrong.remove(&piece) } else { !wrong.insert(piece) };
                            let digests =
                                if was_wrong || !is_good { storage.digests(piece)? } else { Vec::new() };
                            let _ = done.send(Done::Piece { piece, is_good, digests });
                        }
                    }
                    Job::Drop(piece) => storage.drop_unfinished(piece),
                    Job::Select(files) => {
                        storage.select(&files, &*host)?;
                        let _ = done.send(Done::Changed);
                    }
                }
            }
            Ok(())
        })
        .await
    }
}

async fn saved(saving: &mut Option<Saving>) -> (Instant, io::Result<()>) {
    match saving {
        Some((started, task)) => {
            let result = task.await.unwrap_or_else(|_| Err(io::Error::other("internal error while saving")));
            (*started, result)
        }
        None => std::future::pending().await,
    }
}

pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let result = tokio::task::spawn_blocking(work).await;
    result.unwrap_or_else(|_| Err(io::Error::other("internal error while writing")))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use ldm_engine::{TorrentPhase, TorrentPlace};
    use ldm_testserver::Content;
    use ldm_testserver::torrent::TestTorrent;
    use tokio::sync::Semaphore;

    use super::*;

    /// Counts the times when the state was saved while there was no partial file.
    struct Host(PathBuf, AtomicU32);

    impl TorrentHost for Host {
        fn enter(&self, _: TorrentPhase) {}

        fn save(&self, _: Vec<u8>) -> io::Result<()> {
            self.1.fetch_add(u32::from(!self.0.exists()), Ordering::Relaxed);
            Ok(())
        }

        fn rename(&self, _: &str) -> io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn the_state_is_saved_before_anything_is_created() {
        let torrent = TestTorrent::file("a.bin", Content::new(1, 200 * 1024));
        let folder = tempfile::tempdir().unwrap();
        let meta = Arc::new(Metainfo::parse(&torrent.content()).unwrap());
        let host = Arc::new(Host(folder.path().join("a.bin.part"), AtomicU32::new(0)));
        let place = TorrentPlace {
            content: torrent.content().into(),
            directory: folder.path().to_owned(),
            name: "a.bin".into(),
            selected: None,
            resume: None,
        };
        let (storage, _) = Storage::open(meta.clone(), &place, &*host).unwrap();
        let (disk, _done) = Disk::start(meta, Arc::new(storage), host.clone());
        let permit = Arc::new(Semaphore::new(1)).try_acquire_owned().unwrap();
        let data = torrent.piece(0)[..16 * 1024].to_vec();
        disk.send(Job::Write { block: Block { piece: 0, index: 0 }, data, permit });
        disk.finish().await.unwrap();
        assert!(host.0.exists());
        assert_eq!(host.1.load(Ordering::Relaxed), 1);
    }
}
