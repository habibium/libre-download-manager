//! Notices a drive that is too small for the queue before a download fails.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::{gio, glib};
use ldm_ipc::types::{DownloadInfo, DownloadState};

/// Drives are never filled to the last byte.
const RESERVE: u64 = 50_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortage {
    pub folder: PathBuf,
    pub missing: u64,
}

struct Drive {
    id: String,
    free: u64,
}

/// What downloads that will run without anyone's doing still have to write, by folder.
pub fn needs<'a>(downloads: impl IntoIterator<Item = &'a DownloadInfo>) -> BTreeMap<PathBuf, u64> {
    let mut needs = BTreeMap::new();
    for info in downloads {
        let will_run = info.state.is_active() || info.state == DownloadState::Queued;
        if let Some(total) = info.total.filter(|_| will_run) {
            *needs.entry(info.directory.clone()).or_default() += total.saturating_sub(info.downloaded);
        }
    }
    needs
}

/// Asks the drives, without blocking the main loop.
pub async fn shortage(needs: BTreeMap<PathBuf, u64>) -> Option<Shortage> {
    let mut drives = Vec::new();
    for (folder, needed) in needs {
        if let Some(drive) = drive_of(&folder).await {
            drives.push((drive, folder, needed));
        }
    }
    worst(drives)
}

/// Folders on the same drive share its space.
fn worst(folders: Vec<(Drive, PathBuf, u64)>) -> Option<Shortage> {
    let mut drives: BTreeMap<String, (u64, PathBuf, u64)> = BTreeMap::new();
    for (drive, folder, needed) in folders {
        drives.entry(drive.id).or_insert((drive.free, folder, 0)).2 += needed;
    }
    drives
        .into_values()
        .filter(|(_, _, needed)| *needed > 0)
        .map(|(free, folder, needed)| Shortage {
            folder,
            missing: needed.saturating_add(RESERVE).saturating_sub(free),
        })
        .filter(|shortage| shortage.missing > 0)
        .max_by_key(|shortage| shortage.missing)
}

/// The folder itself may not exist yet.
async fn drive_of(folder: &Path) -> Option<Drive> {
    for folder in folder.ancestors() {
        let file = gio::File::for_path(folder);
        let query = gio::FILE_ATTRIBUTE_FILESYSTEM_FREE;
        let Ok(space) = file.query_filesystem_info_future(query, glib::Priority::LOW).await else { continue };
        let id = file
            .query_info_future(
                gio::FILE_ATTRIBUTE_ID_FILESYSTEM,
                gio::FileQueryInfoFlags::NONE,
                glib::Priority::LOW,
            )
            .await
            .ok()?;
        let id = id.attribute_string(gio::FILE_ATTRIBUTE_ID_FILESYSTEM)?.into();
        return Some(Drive { id, free: space.attribute_uint64(gio::FILE_ATTRIBUTE_FILESYSTEM_FREE) });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::info;

    fn on(drive: &str, free: u64, folder: &str, needed: u64) -> (Drive, PathBuf, u64) {
        (Drive { id: drive.into(), free }, folder.into(), needed)
    }

    #[test]
    fn only_downloads_that_will_run_need_space() {
        let with = |id, state, folder: &str| DownloadInfo {
            directory: folder.into(),
            total: Some(1000),
            downloaded: 300,
            ..info(id, state)
        };
        let downloads = [
            with(1, DownloadState::Downloading, "/a"),
            with(2, DownloadState::Queued, "/a"),
            with(3, DownloadState::Paused, "/a"),
            with(4, DownloadState::Completed, "/a"),
            with(5, DownloadState::Retrying, "/b"),
            DownloadInfo { total: None, ..with(6, DownloadState::Downloading, "/c") },
        ];
        let needs = needs(&downloads);
        assert_eq!(needs.into_iter().collect::<Vec<_>>(), [("/a".into(), 1400), ("/b".into(), 700)]);
    }

    #[test]
    fn folders_on_one_drive_share_its_space() {
        const GB: u64 = 1_000_000_000;
        assert_eq!(worst(vec![on("x", 10 * GB, "/a", 6 * GB), on("y", 10 * GB, "/b", 6 * GB)]), None);
        assert_eq!(
            worst(vec![on("x", 10 * GB, "/a", 6 * GB), on("x", 10 * GB, "/b", 6 * GB)]),
            Some(Shortage { folder: "/a".into(), missing: 2 * GB + RESERVE })
        );
    }

    #[test]
    fn the_drive_that_lacks_most_is_named() {
        let shortage = worst(vec![on("x", 0, "/a", 5), on("y", 0, "/b", 900)]);
        assert_eq!(shortage.unwrap().folder, PathBuf::from("/b"));
        assert_eq!(worst(vec![on("x", 0, "/a", 0)]), None);
        assert_eq!(worst(Vec::new()), None);
    }
}
