//! Through the desktop where it can keep only the automatic sleep away, and otherwise through logind.

use std::any::Any;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use std::{env, fs, thread};

use ldm_engine::types::WhenDone;

use super::{Computer, permanent_program};

const APP_ID: &str = "io.github.habibium.LibreDownloadManager";
const APP: &str = "Libre Download Manager";
const REASON: &str = "Downloads are running";
/// Whoever cannot do it says so sooner than that.
const TRIAL: Duration = Duration::from_millis(300);

pub struct Own;

impl Computer for Own {
    fn keep_awake(&self) -> io::Result<Box<dyn Any + Send>> {
        let desktop = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let mut failure = io::Error::from(io::ErrorKind::NotFound);
        for command in inhibitors(&desktop) {
            match Inhibitor::start(&command) {
                Ok(inhibitor) => return Ok(Box::new(inhibitor)),
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }

    fn start_at_login(&self, is_wanted: bool) -> io::Result<()> {
        let folder = config_dir().ok_or(io::ErrorKind::NotFound)?.join("autostart");
        let entry = folder.join(format!("{APP_ID}.Engine.desktop"));
        if !is_wanted {
            return remove(&entry);
        }
        update(&entry, &permanent_program()?)
    }

    fn carry_out(&self, action: WhenDone) -> io::Result<()> {
        let verb = match action {
            WhenDone::Nothing => return Ok(()),
            WhenDone::Sleep => "suspend",
            WhenDone::ShutDown => "poweroff",
        };
        // The second one belongs to elogind.
        match run("systemctl", &["--no-ask-password", verb]) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => run("loginctl", &[verb]),
            result => result,
        }
    }
}

/// The best one first. Each of them ends with the program that it runs, and `cat` ends with this engine,
/// whatever becomes of it.
fn inhibitors(desktop: &str) -> Vec<Vec<String>> {
    let is = |name: &str| desktop.split(':').any(|part| part.eq_ignore_ascii_case(name));
    let mut commands: Vec<Vec<&str>> = Vec::new();
    if is("GNOME") {
        let own = ["--app-id", APP_ID, "--reason", REASON, "--inhibit", "suspend"];
        commands.push([&["gnome-session-inhibit"][..], &own].concat());
    }
    if is("KDE") {
        commands.push(vec!["kde-inhibit", "--power"]);
    }
    for program in ["systemd-inhibit", "elogind-inhibit"] {
        commands.push(vec![program, "--what=sleep", "--mode=block"]);
    }
    let complete = |command: Vec<&str>| {
        let mut command: Vec<String> = command.into_iter().map(str::to_owned).collect();
        if command[0].ends_with("d-inhibit") {
            command.extend([format!("--who={APP}"), format!("--why={REASON}")]);
        }
        command.push("cat".to_owned());
        command
    };
    commands.into_iter().map(complete).collect()
}

struct Inhibitor(Child);

impl Inhibitor {
    fn start(command: &[String]) -> io::Result<Self> {
        let mut child = Command::new(&command[0])
            .args(&command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        thread::sleep(TRIAL);
        match child.try_wait()? {
            None => Ok(Self(child)),
            Some(status) => Err(io::Error::other(format!("{} ended with {status}", command[0]))),
        }
    }
}

impl Drop for Inhibitor {
    fn drop(&mut self) {
        // The end of its input is what `cat` waits for. The other one lets go of the lock at once.
        self.0.stdin.take();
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

fn config_dir() -> Option<PathBuf> {
    let own = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|folder| folder.is_absolute());
    own.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))
}

fn remove(entry: &Path) -> io::Result<()> {
    match fs::remove_file(entry) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Desktops with an entry for that in their settings keep the file and mark it as switched off. That is up to
/// the user.
fn update(entry: &Path, program: &Path) -> io::Result<()> {
    let wanted = content(program);
    let current = fs::read_to_string(entry).unwrap_or_default();
    let is_switched_off = |line: &str| {
        let line = line.replace(' ', "").to_lowercase();
        line == "hidden=true" || line == "x-gnome-autostart-enabled=false"
    };
    if current == wanted || current.lines().any(is_switched_off) {
        return Ok(());
    }
    if let Some(folder) = entry.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = entry.with_extension("new");
    fs::write(&new, wanted)?;
    fs::rename(new, entry)
}

/// `TryExec` keeps the desktop quiet if the program is gone.
fn content(program: &Path) -> String {
    let program = program.to_string_lossy();
    let mut quoted = String::new();
    for c in program.chars() {
        match c {
            // Once for the quotes, and once for the value.
            '"' | '`' | '$' => quoted.extend(['\\', '\\', c]),
            '\\' => quoted.push_str(r"\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    let plain = program.replace('\\', r"\\");
    format!(
        "[Desktop Entry]\nType=Application\nName={APP}\n\
         Comment=Goes on with unfinished and planned downloads\nExec=\"{quoted}\" --detach --notify\n\
         TryExec={plain}\nIcon={APP_ID}\nTerminal=false\nNoDisplay=true\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_keeps_the_computer_awake() {
        let first = |desktop: &str| inhibitors(desktop)[0].join(" ");
        assert!(first("ubuntu:GNOME").starts_with("gnome-session-inhibit --app-id io."));
        assert_eq!(first("KDE"), "kde-inhibit --power cat");
        let expected = "systemd-inhibit --what=sleep --mode=block --who=Libre Download Manager \
                        --why=Downloads are running cat";
        assert_eq!(first("Hyprland"), expected);
        assert_eq!(inhibitors("GNOME").len(), 3);
    }

    #[test]
    fn inhibitors_end() {
        let command = |parts: &[&str]| parts.iter().map(|part| (*part).to_owned()).collect::<Vec<_>>();
        drop(Inhibitor::start(&command(&["cat"])).unwrap());
        assert!(Inhibitor::start(&command(&["false"])).is_err());
        assert!(Inhibitor::start(&command(&["no-such-program-anywhere"])).is_err());
    }

    #[test]
    fn the_entry_follows_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let entry = folder.path().join("autostart/x.desktop");
        update(&entry, Path::new("/opt/a b/ldmd")).unwrap();
        let text = fs::read_to_string(&entry).unwrap();
        assert!(
            text.contains("\nExec=\"/opt/a b/ldmd\" --detach --notify\nTryExec=/opt/a b/ldmd\n"),
            "{text}"
        );
        update(&entry, Path::new("/usr/bin/ldmd")).unwrap();
        assert!(fs::read_to_string(&entry).unwrap().contains("\nTryExec=/usr/bin/ldmd\n"));
        // Switched off in the settings of the desktop.
        let hidden = fs::read_to_string(&entry).unwrap() + "Hidden=true\n";
        fs::write(&entry, &hidden).unwrap();
        update(&entry, Path::new("/opt/ldmd")).unwrap();
        assert_eq!(fs::read_to_string(&entry).unwrap(), hidden);
        remove(&entry).unwrap();
        remove(&entry).unwrap();
        assert!(content(Path::new(r#"/a"$b\c%d/ldmd"#)).contains(r#"Exec="/a\\"\\$b\\\\c%%d/ldmd""#));
    }
}
