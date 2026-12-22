use std::process::Command;

use ldm_engine::types::DownloadInfo;

const APP_ID: &str = "io.github.habibium.LibreDownloadManager";

pub fn notifier(title: &str, download: &DownloadInfo) -> Command {
    // The body may contain markup, and the name comes from a server.
    let name = download.filename.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut command = Command::new("notify-send");
    command
        .args(["--app-name=Libre Download Manager", &format!("--icon={APP_ID}")])
        .arg(format!("--hint=string:desktop-entry:{APP_ID}"))
        .args(["--", title, &name]);
    command
}
