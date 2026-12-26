//! What a Mac wants from a program that did not come from an installer.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::task::spawn_blocking;

use crate::process::Call;

const PATIENCE: Duration = Duration::from_secs(60);

/// Programs that quarantine what they write pass that on to those they start.
pub async fn unquarantine(folder: &Path) {
    fn visit(path: &Path) {
        let _ = rustix::fs::lremovexattr(path, "com.apple.quarantine");
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            visit(&entry.path());
        }
    }
    let folder = folder.to_owned();
    let _ = spawn_blocking(move || visit(&folder)).await;
}

/// Processors of Apple run nothing without a signature, but one without a name will do.
pub async fn sign(program: &Path) -> bool {
    let call = Call {
        program: PathBuf::from("/usr/bin/codesign"),
        arguments: ["--force", "--sign", "-"]
            .map(OsString::from)
            .into_iter()
            .chain([program.into()])
            .collect(),
        environment: Vec::new(),
        longest_line: 4096,
        folder: None,
    };
    let answer = call.output(PATIENCE).await.ok().flatten();
    answer.is_some_and(|(status, _)| status.is_some_and(|status| status.success()))
}
