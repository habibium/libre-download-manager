use std::collections::HashSet;
use std::process::{Command, Stdio};

use ldm_engine::Engine;
use ldm_engine::types::{DownloadInfo, DownloadState, EngineEvent};
use tokio::sync::broadcast::error::RecvError;

const APP_ID: &str = "io.github.habibium.LibreDownloadManager";

/// Announces downloads that end, whether or not the app is open.
pub async fn run(engine: Engine) {
    let (snapshot, mut events) = engine.subscribe();
    let mut running: HashSet<u64> =
        snapshot.downloads.iter().filter(|d| d.state.can_pause()).map(|d| d.id).collect();
    loop {
        match events.recv().await {
            Ok(EngineEvent::Added(download) | EngineEvent::Updated(download)) => {
                if download.state.can_pause() {
                    running.insert(download.id);
                } else if running.remove(&download.id) {
                    announce(&download);
                }
            }
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return,
        }
    }
}

fn announce(download: &DownloadInfo) {
    let title = match download.state {
        DownloadState::Completed => "Download finished",
        DownloadState::Failed => "Download failed",
        _ => return,
    };
    // The body may contain markup, and the name comes from a server.
    let name = download.filename.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let spawned = Command::new("notify-send")
        .args(["--app-name=Libre Download Manager", &format!("--icon={APP_ID}")])
        .arg(format!("--hint=string:desktop-entry:{APP_ID}"))
        .args(["--", title, &name])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = spawned {
        tokio::task::spawn_blocking(move || child.wait());
    }
}
