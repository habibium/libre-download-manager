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
        let mut saving: Option<(Instant, JoinHandle<io::Result<()>>)> = None;
        // Empty files need nobody to send them.
        let mut next_save = Some(Instant::now());
        let mut earliest = Instant::now();
        let result = loop {
            tokio::select! {
                job = jobs.recv() => {
                    let Some(job) = job else { break Ok(()) };
                    let mut batch = vec![job];
                    while batch.len() < MAX_BATCH && let Ok(job) = jobs.try_recv() {
                        batch.push(job);
                    }
                    if let Err(error) = self.process(batch).await {
                        break Err(error);
                    }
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
                    saving = Some((Instant::now(), task));
                }
                (started, result) = saved(&mut saving), if saving.is_some() => {
                    saving = None;
                    // Do not keep a slow disk busy with syncing.
                    earliest = Instant::now() + SAVE_INTERVAL.max(started.elapsed() * 5);
                    if let Err(error) = result {
                        break Err(error);
                    }
                    let _ = self.done.send(Done::Saved);
                }
            }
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

async fn saved(saving: &mut Option<(Instant, JoinHandle<io::Result<()>>)>) -> (Instant, io::Result<()>) {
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
