use std::env;
use std::path::PathBuf;
use std::process::Command;

use ldm_engine::types::DownloadInfo;
use serde_json::json;

const APP: &str = "Libre Download Manager";

/// Only an app may show notifications. The one around this engine does it without opening a window
/// when it finds this variable.
pub fn notifier(title: &str, download: &DownloadInfo) -> Command {
    let app = env::current_exe().and_then(|exe| exe.canonicalize()).map(|exe| exe.with_file_name(APP));
    let mut command = Command::new(app.unwrap_or_else(|_| PathBuf::from(APP)));
    let message = json!({ "id": download.id, "title": title, "body": download.filename });
    command.env("LDM_NOTIFICATION", message.to_string());
    command
}
