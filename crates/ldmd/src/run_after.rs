//! Starts the program that the user wants to run after each download.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;

use ldm_engine::Engine;
use ldm_engine::types::{DownloadId, DownloadInfo, DownloadState, EngineEvent};
use tokio::sync::broadcast::error::RecvError;
use tokio::task::spawn_blocking;

const FILE: &str = "{file}";
/// It only waits.
const STACK: usize = 64 * 1024;

/// Runs as long as the engine.
pub async fn run(engine: Engine) {
    let (snapshot, mut events) = engine.subscribe();
    let mut known = Known::default();
    for download in &snapshot.downloads {
        known.has_finished(download);
    }
    loop {
        let finished: Vec<DownloadInfo> = match events.recv().await {
            Ok(EngineEvent::Added(download) | EngineEvent::Updated(download)) => {
                Vec::from_iter(known.has_finished(&download).then_some(download))
            }
            Ok(EngineEvent::Removed(id)) => {
                known.0.remove(&id);
                continue;
            }
            Ok(_) => continue,
            // Too many small ones at once; each of them counts all the same.
            Err(RecvError::Lagged(_)) => {
                let (snapshot, new) = engine.subscribe();
                events = new;
                snapshot.downloads.into_iter().filter(|download| known.has_finished(download)).collect()
            }
            Err(RecvError::Closed) => return,
        };
        for download in finished {
            let command = engine.settings().run_after;
            if command.is_empty() {
                continue;
            }
            let name = command[0].clone();
            let started = spawn_blocking(move || start(&command, &finished_file(download))).await;
            if let Err(error) = started.unwrap_or_else(|error| Err(io::Error::other(error))) {
                eprintln!("cannot start {name} after a download: {error}");
            }
        }
    }
}

/// Whether the file of each download was complete when it was last heard of.
#[derive(Default)]
struct Known(HashMap<DownloadId, bool>);

impl Known {
    /// True once for each time that a file gets complete.
    fn has_finished(&mut self, download: &DownloadInfo) -> bool {
        if download.state == DownloadState::Processing {
            // Unpacked by hand, it was complete before.
            self.0.entry(download.id).or_insert(false);
            return false;
        }
        let has_file = download.state.has_file();
        let had_file = self.0.insert(download.id, has_file).unwrap_or(false);
        has_file && !had_file
    }
}

/// Or the folder with its content, if the archive was deleted.
fn finished_file(download: DownloadInfo) -> PathBuf {
    let path = download.path();
    download.unpacked.filter(|_| !path.exists()).unwrap_or(path)
}

/// Without a shell, so a name cannot be more than a name.
fn start(command: &[String], file: &PathBuf) -> io::Result<()> {
    let (program, arguments) = command.split_first().ok_or(io::ErrorKind::InvalidInput)?;
    let fill = |argument: &String| {
        let mut filled = OsString::new();
        for (index, part) in argument.split(FILE).enumerate() {
            if index > 0 {
                filled.push(file);
            }
            filled.push(part);
        }
        filled
    };
    let mut command = Command::new(program);
    command.args(arguments.iter().map(fill)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // It goes on when the engine ends.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};

        let flags = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        std::os::windows::process::CommandExt::creation_flags(&mut command, flags);
    }
    let mut child = command.spawn()?;
    // Somebody has to take note of its end. Those threads that write to the disk are too few for that.
    let _ = thread::Builder::new().name("run-after".into()).stack_size(STACK).spawn(move || child.wait());
    Ok(())
}
