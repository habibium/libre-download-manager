use std::collections::HashSet;
#[cfg(not(windows))]
use std::process::{Command, Stdio};
use std::time::Duration;

use ldm_engine::Engine;
use ldm_engine::types::{DownloadInfo, DownloadState, EngineEvent};
use tokio::sync::broadcast::error::RecvError;

const WITHDRAWAL_TIME: Duration = Duration::from_millis(500);
#[cfg(not(windows))]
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
                    tokio::spawn(announce(engine.clone(), download));
                }
            }
            Ok(_) | Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => return,
        }
    }
}

async fn announce(engine: Engine, download: DownloadInfo) {
    let title = match download.state {
        DownloadState::Completed => "Download finished",
        DownloadState::Failed => {
            // A failed capture is withdrawn at once, and the browser goes on by itself.
            tokio::time::sleep(WITHDRAWAL_TIME).await;
            if !engine.get(download.id).is_ok_and(|now| now.state == DownloadState::Failed) {
                return;
            }
            "Download failed"
        }
        _ => return,
    };
    show(title, download);
}

#[cfg(windows)]
fn show(title: &'static str, download: DownloadInfo) {
    tokio::task::spawn_blocking(move || {
        if let Err(error) = crate::platform::toast::show(title, &download) {
            eprintln!("cannot show a notification: {error}");
        }
    });
}

#[cfg(not(windows))]
fn show(title: &str, download: DownloadInfo) {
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
