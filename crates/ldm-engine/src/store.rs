//! Saved state: `settings.json` and one `downloads/<id>.json` per download.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ldm_types::{DownloadId, DownloadState, Settings};
use serde::{Deserialize, Serialize};

use crate::segments::Span;
use crate::transport::Response;

/// An engine that is just shutting down still holds the lock.
const LOCK_TIMEOUT: Duration = Duration::from_secs(3);

/// What the server said about the file, to recognise it again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Remote {
    pub total: Option<u64>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub ranges: bool,
}

impl Remote {
    pub fn new(response: &Response, total: Option<u64>, ranges: bool) -> Self {
        let header = |name| response.header(name).map(str::to_owned);
        Self { total, etag: header("etag"), last_modified: header("last-modified"), ranges }
    }

    /// `If-Range` accepts strong validators only.
    pub fn if_range(&self) -> Option<&str> {
        match &self.etag {
            Some(etag) if !etag.starts_with("W/") => Some(etag),
            _ => self.last_modified.as_deref(),
        }
    }

    pub fn is_same_file(&self, response: &Response, total: Option<u64>) -> bool {
        let opaque = |etag: &str| etag.trim_start_matches("W/").to_owned();
        let same_validator = match (&self.etag, response.header("etag")) {
            (Some(old), Some(new)) => opaque(old) == opaque(new),
            _ => match (&self.last_modified, response.header("last-modified")) {
                (Some(old), Some(new)) => old == new,
                _ => true,
            },
        };
        same_validator && (self.total.is_none() || total.is_none() || self.total == total)
    }
}

/// Holds cookies until the download is finished, so there is no `Debug`.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Record {
    pub id: DownloadId,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub directory: PathBuf,
    pub filename: String,
    /// Chosen by the user or the browser, so the server's suggestion is ignored.
    pub filename_fixed: bool,
    /// Name of the partial file in `directory`.
    pub part: Option<String>,
    pub remote: Option<Remote>,
    pub spans: Vec<Span>,
    pub connections: Option<u32>,
    pub speed_limit: u64,
    pub state: DownloadState,
    pub error: Option<String>,
    pub created_at: u64,
    pub finished_at: Option<u64>,
    /// Lower starts first.
    pub queue_position: u64,
    /// Set right before the partial file gets its final name.
    pub finalizing: bool,
}

impl Record {
    pub fn part_path(&self) -> Option<PathBuf> {
        self.part.as_ref().map(|part| self.directory.join(part))
    }

    pub fn forget_progress(&mut self) {
        self.part = None;
        self.remote = None;
        self.spans.clear();
        self.finalizing = false;
    }

    pub fn downloaded(&self) -> u64 {
        self.spans.iter().map(|span| span.done - span.start).sum()
    }
}

pub(crate) struct Store {
    dir: PathBuf,
    /// Keeps a second engine away from this state. `None` once closed.
    lock: Option<File>,
}

impl Store {
    pub fn open(dir: &Path) -> io::Result<Self> {
        create_private_dir(dir)?;
        create_private_dir(&dir.join("downloads"))?;
        let lock = private_file(&dir.join("engine.lock"), OpenOptions::new().create(true).truncate(false))?;
        let deadline = Instant::now() + LOCK_TIMEOUT;
        while let Err(error) = lock.try_lock() {
            match error {
                fs::TryLockError::WouldBlock if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                fs::TryLockError::WouldBlock => {
                    return Err(io::Error::new(
                        io::ErrorKind::ResourceBusy,
                        "the download engine is already running",
                    ));
                }
                fs::TryLockError::Error(error) => return Err(error),
            }
        }
        Ok(Self { dir: dir.to_owned(), lock: Some(lock) })
    }

    /// Leaves the state to another engine; nothing is written from here on.
    pub fn close(&mut self) {
        self.lock = None;
    }

    fn check_open(&self) -> io::Result<()> {
        match self.lock {
            Some(_) => Ok(()),
            None => Err(io::Error::other("the engine has been shut down")),
        }
    }

    pub fn load_settings(&self) -> Option<Settings> {
        read_json(&self.dir.join("settings.json"))
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        self.check_open()?;
        write_json(&self.dir.join("settings.json"), settings)
    }

    pub fn load_downloads(&self) -> io::Result<Vec<Record>> {
        let mut records = Vec::new();
        for entry in fs::read_dir(self.dir.join("downloads"))? {
            let path = entry?.path();
            if path.extension().is_some_and(|extension| extension == "json") {
                records.extend(read_json::<Record>(&path));
            }
        }
        Ok(records)
    }

    pub fn save_download(&self, record: &Record) -> io::Result<()> {
        self.check_open()?;
        write_json(&self.download_path(record.id), record)
    }

    pub fn delete_download(&self, id: DownloadId) -> io::Result<()> {
        self.check_open()?;
        ignore_missing(fs::remove_file(self.download_path(id)))
    }

    fn download_path(&self, id: DownloadId) -> PathBuf {
        self.dir.join("downloads").join(format!("{id}.json"))
    }
}

pub(crate) fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Unreadable files are set aside instead of stopping the engine.
fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("cannot read {}: {error}", path.display());
            }
            return None;
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Some(value),
        Err(error) => {
            eprintln!("ignoring damaged {}: {error}", path.display());
            let _ = fs::rename(path, path.with_extension("damaged"));
            None
        }
    }
}

/// Atomic even across a power failure: the old version stays until the new one is on disk.
fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = private_file(&temporary, OpenOptions::new().create(true).truncate(true))?;
    file.write_all(&serde_json::to_vec(value)?)?;
    file.sync_data()?;
    fs::rename(&temporary, path)
}

fn private_file(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options.write(true).open(path)
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        builder.mode(0o700).create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    builder.create(dir)
}
