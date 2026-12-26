//! With the programs that come with macOS. None of this needs an administrator.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::{env, fs, io, process};

use ldm_engine::types::WhenDone;

use super::{Computer, permanent_program};

const APP_ID: &str = "io.github.habibium.LibreDownloadManager";

pub struct Own;

impl Computer for Own {
    fn keep_awake(&self) -> io::Result<Box<dyn Any + Send>> {
        // The screen may go dark. It also ends when this process does.
        let child = Command::new("/usr/bin/caffeinate")
            .args(["-i", "-w", &process::id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Box::new(Caffeine(child)))
    }

    /// Counts from the next login on, when launchd reads the folder.
    fn start_at_login(&self, is_wanted: bool) -> io::Result<()> {
        let home = env::home_dir().ok_or(io::ErrorKind::NotFound)?;
        let agent = home.join(format!("Library/LaunchAgents/{APP_ID}.Engine.plist"));
        if !is_wanted {
            return match fs::remove_file(&agent) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        update(&agent, &permanent_program()?)
    }

    /// Lets the system ask for the permission as long as somebody can give it.
    fn prepare(&self, action: WhenDone) {
        if action == WhenDone::ShutDown {
            let _ = run("/usr/bin/osascript", &["-e", "tell application \"System Events\" to get name"]);
        }
    }

    fn carry_out(&self, action: WhenDone) -> io::Result<()> {
        match action {
            WhenDone::Nothing => Ok(()),
            WhenDone::Sleep => run("/usr/bin/pmset", &["sleepnow"]),
            // As in the Apple menu, so programs with unsaved work can object.
            WhenDone::ShutDown => {
                run("/usr/bin/osascript", &["-e", "tell application \"System Events\" to shut down"])
            }
        }
    }
}

struct Caffeine(Child);

impl Drop for Caffeine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run(program: &str, arguments: &[&str]) -> io::Result<()> {
    let output = Command::new(program).args(arguments).stdin(Stdio::null()).output()?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(format!("{program}: {}", message.trim())))
}

fn update(agent: &Path, program: &Path) -> io::Result<()> {
    let wanted = content(program);
    if fs::read_to_string(agent).is_ok_and(|current| current == wanted) {
        return Ok(());
    }
    if let Some(folder) = agent.parent() {
        fs::create_dir_all(folder)?;
    }
    let new: PathBuf = agent.with_extension("new");
    fs::write(&new, wanted)?;
    fs::rename(new, agent)
}

fn content(program: &Path) -> String {
    let program = program.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{APP_ID}.Engine</string>
    <key>AssociatedBundleIdentifiers</key>
    <string>{APP_ID}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{program}</string>
        <string>--detach</string>
        <string>--notify</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_follows_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let agent = folder.path().join("LaunchAgents/x.plist");
        update(&agent, Path::new("/Applications/A & B.app/ldmd")).unwrap();
        let text = fs::read_to_string(&agent).unwrap();
        assert!(text.contains("<string>/Applications/A &amp; B.app/ldmd</string>"), "{text}");
        let checked = Command::new("/usr/bin/plutil").arg("-lint").arg(&agent).output().unwrap();
        assert!(checked.status.success());
    }
}
