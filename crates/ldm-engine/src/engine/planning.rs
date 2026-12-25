//! When downloads run, and what happens after them.

use ldm_types::{DownloadId, DownloadInfo, EngineStatus, QueueMove, WhenDone};

use super::Engine;
use crate::Result;
use crate::error::Error;

impl Engine {
    pub fn status(&self) -> EngineStatus {
        EngineStatus::default()
    }

    /// Whoever runs the engine carries it out.
    pub fn set_when_done(&self, _action: WhenDone) -> EngineStatus {
        EngineStatus::default()
    }

    /// Changes the place among the queued downloads of the same priority.
    pub async fn move_in_queue(&self, _id: DownloadId, _to: QueueMove) -> Result<DownloadInfo> {
        Err(Error::WrongState("not implemented"))
    }

    /// `None` starts it as soon as there is a place.
    pub async fn set_start_at(&self, _id: DownloadId, _start_at: Option<u64>) -> Result<DownloadInfo> {
        Err(Error::WrongState("not implemented"))
    }

    /// Unpacks a finished archive into a folder next to it.
    pub async fn unpack(&self, _id: DownloadId) -> Result<DownloadInfo> {
        Err(Error::WrongState("not implemented"))
    }
}
