//! Embeddable download engine.
//!
//! Knows nothing about processes, sockets or IPC, so that phones can link it as
//! a library. All network access goes through [`Transport`].

mod error;
mod transport;

use std::path::PathBuf;
use std::sync::Arc;

pub use error::Error;
pub use ldm_types as types;
use ldm_types::{AddRequest, DownloadId, DownloadInfo, EngineEvent, Settings, SettingsPatch, Snapshot};
use tokio::sync::broadcast;
pub use transport::{Body, BoxFuture, Request, Response, Transport, TransportError};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Settings and one state file per download. Made private to the user,
    /// because the state of unfinished downloads includes their cookies.
    pub state_dir: PathBuf,
    /// Used until the user picks another folder in the settings.
    pub default_download_dir: PathBuf,
}

/// Cheap to clone; all clones drive the same engine.
#[derive(Clone)]
pub struct Engine {}

#[allow(unused_variables)]
impl Engine {
    /// Loads the saved state and continues every download that was queued or
    /// running when the previous engine stopped. Needs a Tokio runtime.
    pub async fn open(config: EngineConfig) -> Result<Self> {
        unimplemented!()
    }

    pub async fn open_with_transport(config: EngineConfig, transport: Arc<dyn Transport>) -> Result<Self> {
        unimplemented!()
    }

    pub async fn add(&self, request: AddRequest) -> Result<DownloadInfo> {
        unimplemented!()
    }

    /// Oldest first.
    pub fn list(&self) -> Vec<DownloadInfo> {
        unimplemented!()
    }

    pub fn get(&self, id: DownloadId) -> Result<DownloadInfo> {
        unimplemented!()
    }

    /// Returns once the partial data and state are safely on disk.
    pub async fn pause(&self, id: DownloadId) -> Result<DownloadInfo> {
        unimplemented!()
    }

    /// Continues a paused, retries a failed, restarts a cancelled download.
    pub async fn resume(&self, id: DownloadId) -> Result<DownloadInfo> {
        unimplemented!()
    }

    /// Stops and deletes the partial data, but keeps the entry.
    pub async fn cancel(&self, id: DownloadId) -> Result<DownloadInfo> {
        unimplemented!()
    }

    /// Forgets the download. Partial data is always deleted, a finished file
    /// only with `delete_file`.
    pub async fn remove(&self, id: DownloadId, delete_file: bool) -> Result<()> {
        unimplemented!()
    }

    pub async fn set_speed_limit(&self, id: DownloadId, bytes_per_second: u64) -> Result<DownloadInfo> {
        unimplemented!()
    }

    pub async fn pause_all(&self) -> Result<()> {
        unimplemented!()
    }

    /// Paused downloads only; failed and cancelled ones stay as they are.
    pub async fn resume_all(&self) -> Result<()> {
        unimplemented!()
    }

    /// Drops completed, failed and cancelled entries; finished files stay.
    pub async fn clear_finished(&self) -> Result<()> {
        unimplemented!()
    }

    pub fn settings(&self) -> Settings {
        unimplemented!()
    }

    /// Takes effect immediately, including on running downloads.
    pub async fn update_settings(&self, patch: SettingsPatch) -> Result<Settings> {
        unimplemented!()
    }

    /// The current state plus every event after it. A receiver that lags
    /// should call this again.
    pub fn subscribe(&self) -> (Snapshot, broadcast::Receiver<EngineEvent>) {
        unimplemented!()
    }

    /// Whether anything is running or queued.
    pub fn is_busy(&self) -> bool {
        unimplemented!()
    }

    /// Stops all transfers and saves progress. Downloads that were running or
    /// queued continue on the next `open`.
    pub async fn shutdown(&self) {
        unimplemented!()
    }
}
