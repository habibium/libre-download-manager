//! Finds the programs: our own ones, then those of the user.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime};
use std::{env, fs, io};

use ldm_engine::types::ToolOrigin;

use crate::Options;
use crate::catalogue::Target;
use crate::process::Call;
use crate::version::Version;

/// The first start of a downloaded program takes long where the system examines it.
const PROBE_PATIENCE: Duration = Duration::from_secs(60);
/// In times of what the attempt took.
const PAUSE_AFTER_FAILURE: u32 = 10;
const MAX_ANSWER: usize = 64 * 1024;
/// Older ones do not know `--js-runtimes`.
const OLDEST_YT_DLP: &str = "2025.11.12";
/// yt-dlp itself complains from then on.
const OLD_SYSTEM: u64 = 90;
const OLD_OWN: u64 = 45;
/// In [`Bundled::command`].
const YT_DLP_PLACE: &str = "{yt-dlp}";

/// Programs that an app brings along.
#[derive(Debug, Clone, Default)]
pub struct Bundled {
    /// The program and its first arguments. `{yt-dlp}` stands for the newest copy of `yt_dlp`.
    pub command: Vec<OsString>,
    pub environment: Vec<(String, OsString)>,
    /// The file `yt-dlp` of a release, which Python runs.
    pub yt_dlp: Option<PathBuf>,
    /// For newer copies of that file. Without it there are no updates.
    pub updates: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    /// As yt-dlp expects it, such as `quickjs:/path/to/qjs`.
    pub js_runtime: Option<String>,
}

/// Keeps a version from being deleted.
#[derive(Debug)]
pub struct Lease;

#[derive(Debug, Clone)]
pub struct Tool {
    pub path: PathBuf,
    pub version: Version,
    pub origin: ToolOrigin,
    _lease: Option<Arc<Lease>>,
}

/// All that there is for one job. The files stay as long as this lives.
#[derive(Debug, Clone, Default)]
pub struct Kit {
    pub yt_dlp: Option<Tool>,
    /// Arguments between the program and ours.
    pub leading: Vec<OsString>,
    pub environment: Vec<(String, OsString)>,
    pub ffmpeg: Option<Tool>,
    pub js: Option<Tool>,
    /// For `--js-runtimes`.
    pub js_runtime: Option<OsString>,
    /// On the computer, but of no use.
    pub too_old: Option<Tool>,
}

impl Kit {
    pub fn has_old_yt_dlp(&self) -> bool {
        self.yt_dlp.as_ref().is_some_and(|tool| {
            let limit = if tool.origin == ToolOrigin::System { OLD_SYSTEM } else { OLD_OWN };
            tool.version.age_in_days().is_some_and(|age| age > limit)
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    YtDlp,
    Ffmpeg,
    Deno,
    Node,
    Bun,
    QuickJs,
}

impl Kind {
    /// In the order in which to take them. The first ones are the fastest.
    const RUNTIMES: [Self; 4] = [Self::Deno, Self::Node, Self::Bun, Self::QuickJs];

    fn program(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::Ffmpeg => "ffmpeg",
            Self::Deno => "deno",
            Self::Node => "node",
            Self::Bun => "bun",
            Self::QuickJs => "qjs",
        }
    }

    fn question(self) -> &'static [&'static str] {
        match self {
            Self::YtDlp => &["--ignore-config", "--version"],
            Self::Ffmpeg => &["-version"],
            // Knows nothing else.
            Self::QuickJs => &["--help"],
            _ => &["--version"],
        }
    }

    /// The word before the version, if there is one.
    fn mark(self) -> &'static str {
        match self {
            Self::YtDlp | Self::Node | Self::Bun => "",
            Self::Ffmpeg => "ffmpeg version ",
            Self::Deno => "deno ",
            Self::QuickJs => "QuickJS-ng version ",
        }
    }

    fn oldest(self) -> &'static str {
        match self {
            Self::YtDlp => OLDEST_YT_DLP,
            Self::Ffmpeg => "0",
            Self::Deno => "2.3.0",
            Self::Node => "22",
            Self::Bun => "1.2.11",
            // Takes minutes for YouTube before that.
            Self::QuickJs => "0.12.0",
        }
    }

    fn runtime(self) -> &'static str {
        if self == Self::QuickJs { "quickjs" } else { self.program() }
    }

    fn version_in(self, answer: &str) -> Option<Version> {
        let line =
            answer.lines().map(str::trim).find(|line| line.starts_with(self.mark()) && !line.is_empty())?;
        let version = line[self.mark().len()..].split_whitespace().next()?.trim_start_matches('v');
        let is_number = |c: char| c.is_ascii_digit();
        // Without a word before it, this may be a complaint that begins with the path of the program.
        let is_version =
            if self.mark().is_empty() { version.starts_with(is_number) } else { version.contains(is_number) };
        is_version.then(|| Version::new(version))
    }
}

/// What a program has said, or that it did not start.
struct Answer {
    stamp: Stamp,
    version: Option<Version>,
    /// It may start again, once there is more memory or an update is over.
    until: Option<Instant>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
struct Stamp(u64, Option<SystemTime>);

pub struct Programs {
    search: Vec<PathBuf>,
    bundled: Option<Bundled>,
    /// What programs have said about their version.
    answers: tokio::sync::Mutex<HashMap<PathBuf, Answer>>,
    leases: Mutex<HashMap<PathBuf, Weak<Lease>>>,
}

impl Programs {
    pub fn new(options: &Options) -> Self {
        Self {
            search: options.search.clone(),
            bundled: options.bundled.clone(),
            answers: tokio::sync::Mutex::default(),
            leases: Mutex::default(),
        }
    }

    pub fn bundled(&self) -> Option<&Bundled> {
        self.bundled.as_ref()
    }

    /// Where our own programs are, each in a folder with its version.
    pub fn folder(&self, state: &Path) -> PathBuf {
        match self.bundled.as_ref().and_then(|bundled| bundled.updates.clone()) {
            Some(folder) => folder,
            None => state.join("tools"),
        }
    }

    pub async fn kit(&self, state: &Path) -> Kit {
        match &self.bundled {
            Some(bundled) => self.bundled_kit(bundled).await,
            None => self.own_kit(&state.join("tools")).await,
        }
    }

    async fn own_kit(&self, folder: &Path) -> Kit {
        let mut kit = Kit::default();
        let own = self.own(folder, Kind::YtDlp).await;
        let system = self.of_the_system(Kind::YtDlp).await;
        kit.yt_dlp = match (own, system) {
            // Of two that work, the newer one understands more sites.
            (Some(own), Ok(system)) if system.version > own.version => Some(system),
            (Some(own), _) => Some(own),
            (None, Ok(system)) => Some(system),
            (None, Err(too_old)) => {
                kit.too_old = too_old;
                None
            }
        };
        kit.ffmpeg = match self.own(folder, Kind::Ffmpeg).await {
            Some(own) => Some(own),
            None => self.of_the_system(Kind::Ffmpeg).await.ok(),
        };
        let mut runtime = None;
        for kind in Kind::RUNTIMES {
            // Ours is small, but takes five times as long as the others.
            if runtime.is_none() && kind == Kind::QuickJs {
                runtime = self.own(folder, kind).await.map(|tool| (kind, tool));
            }
            if runtime.is_none() {
                runtime = self.of_the_system(kind).await.ok().map(|tool| (kind, tool));
            }
        }
        if let Some((kind, tool)) = runtime {
            let mut value = OsString::from(format!("{}:", kind.runtime()));
            value.push(&tool.path);
            (kit.js, kit.js_runtime) = (Some(tool), Some(value));
        }
        kit
    }

    async fn bundled_kit(&self, bundled: &Bundled) -> Kit {
        let Some((program, leading)) = bundled.command.split_first() else { return Kit::default() };
        let mut kit = Kit { environment: bundled.environment.clone(), ..Kit::default() };
        let command = |copy: Option<&Path>| -> Vec<OsString> {
            let place = |argument: &OsString| match copy {
                Some(copy) if argument == YT_DLP_PLACE => copy.into(),
                _ => argument.clone(),
            };
            leading.iter().map(place).collect()
        };
        let program = PathBuf::from(program);
        let version = self.ask(Kind::YtDlp, &program, command(bundled.yt_dlp.as_deref()), &kit.environment);
        let shipped = version.await.unwrap_or_else(|| Version::new("0"));
        let newer = bundled.updates.as_deref().and_then(|folder| newest(folder, Kind::YtDlp));
        let (version, copy) = match newer {
            Some((version, copy)) if version > shipped => (version, Some(copy)),
            _ => (shipped, bundled.yt_dlp.clone()),
        };
        kit.leading = command(copy.as_deref());
        let lease = copy.as_deref().map(|copy| self.lease(copy));
        kit.yt_dlp = Some(Tool { path: program, version, origin: ToolOrigin::Bundled, _lease: lease });
        let part = |path: PathBuf| Tool {
            path,
            version: Version::new(""),
            origin: ToolOrigin::Bundled,
            _lease: None,
        };
        kit.ffmpeg = bundled.ffmpeg.clone().map(part);
        kit.js_runtime = bundled.js_runtime.clone().map(Into::into);
        let path_of = |runtime: &String| runtime.split_once(':').map_or("", |(_, path)| path).into();
        kit.js = bundled.js_runtime.as_ref().map(path_of).map(part);
        kit
    }

    /// The newest that starts.
    async fn own(&self, folder: &Path, kind: Kind) -> Option<Tool> {
        let (_, folder) = newest(folder, kind)?;
        let path = folder.join(own_program(kind));
        // Before anybody can delete it.
        let lease = self.lease(&folder);
        let version = self.ask(kind, &path, Vec::new(), &[]).await?;
        Some(Tool { path, version, origin: ToolOrigin::Own, _lease: Some(lease) })
    }

    /// `Err` with one that is too old, if there is any.
    async fn of_the_system(&self, kind: Kind) -> Result<Tool, Option<Tool>> {
        let mut too_old = None;
        for folder in &self.search {
            let path = folder.join(format!("{}{}", kind.program(), env::consts::EXE_SUFFIX));
            if !is_executable(&path) {
                continue;
            }
            let Some(version) = self.ask(kind, &path, Vec::new(), &[]).await else { continue };
            let is_usable = version >= Version::new(kind.oldest());
            let tool = Tool { path, version, origin: ToolOrigin::System, _lease: None };
            if is_usable {
                return Ok(tool);
            }
            too_old.get_or_insert(tool);
        }
        Err(too_old)
    }

    /// Its version, or `None` if it does not start. Asks again only after it has changed, or after a failure when
    /// some time has passed.
    async fn ask(
        &self,
        kind: Kind,
        program: &Path,
        mut arguments: Vec<OsString>,
        environment: &[(String, OsString)],
    ) -> Option<Version> {
        let key = arguments.iter().rev().map(Path::new).find(|path| path.is_absolute()).unwrap_or(program);
        let (key, stamp) = (key.to_owned(), stamp(key)?);
        let mut answers = self.answers.lock().await;
        if let Some(known) = answers.get(&key)
            && known.stamp == stamp
            && known.until.is_none_or(|until| Instant::now() < until)
        {
            return known.version.clone();
        }
        arguments.extend(kind.question().iter().map(OsString::from));
        let call = Call {
            program: program.to_owned(),
            arguments,
            environment: environment
                .iter()
                .map(|(name, value)| (name.clone(), Some(value.clone())))
                .collect(),
            longest_line: MAX_ANSWER,
            folder: None,
        };
        let start = Instant::now();
        let answer = call.output(PROBE_PATIENCE).await.ok().flatten();
        let version = answer.and_then(|(_, answer)| kind.version_in(&answer));
        // One that hangs is asked less often, because everybody waits for it.
        let until = version.is_none().then(|| Instant::now() + start.elapsed() * PAUSE_AFTER_FAILURE);
        answers.insert(key, Answer { stamp, version: version.clone(), until });
        version
    }

    /// Whether what was just unpacked works here.
    pub async fn starts(&self, name: &str, program: &Path) -> bool {
        let kinds = [Kind::YtDlp, Kind::Ffmpeg, Kind::QuickJs];
        let Some(kind) = kinds.into_iter().find(|kind| own_name(*kind) == name) else { return false };
        // The file may be another one than a moment ago, with the same size and time.
        self.answers.lock().await.remove(program);
        self.ask(kind, program, Vec::new(), &[]).await.is_some()
    }

    fn lease(&self, path: &Path) -> Arc<Lease> {
        let mut leases = self.leases.lock().unwrap();
        if let Some(lease) = leases.get(path).and_then(Weak::upgrade) {
            return lease;
        }
        let lease = Arc::new(Lease);
        leases.insert(path.to_owned(), Arc::downgrade(&lease));
        lease
    }

    fn is_leased(&self, path: &Path) -> bool {
        self.leases.lock().unwrap().get(path).is_some_and(|lease| lease.strong_count() > 0)
    }

    /// Deletes our own versions, except for the newest of each with `keep_newest`, and for those that
    /// somebody works with. False if there were any of the latter. Blocks.
    pub fn delete(&self, folder: &Path, keep_newest: bool) -> io::Result<bool> {
        let mut is_all = true;
        for kind in [Kind::YtDlp, Kind::Ffmpeg, Kind::QuickJs] {
            let mut versions = versions(folder, kind);
            versions.sort_by(|(a, _), (b, _)| b.cmp(a));
            for (_, path) in versions.into_iter().skip(usize::from(keep_newest)) {
                if self.is_leased(&path) {
                    is_all = false;
                    continue;
                }
                if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) }?;
            }
        }
        Ok(is_all)
    }
}

/// Begins the name of its folder in ours.
fn own_name(kind: Kind) -> &'static str {
    if kind == Kind::QuickJs { "quickjs" } else { kind.program() }
}

pub fn own_program_of(name: &str) -> String {
    match name {
        "yt-dlp" => Target::current().yt_dlp().map_or("yt-dlp", |release| release.program).to_owned(),
        "quickjs" => format!("qjs{}", env::consts::EXE_SUFFIX),
        _ => format!("{name}{}", env::consts::EXE_SUFFIX),
    }
}

fn own_program(kind: Kind) -> String {
    own_program_of(own_name(kind))
}

fn versions(folder: &Path, kind: Kind) -> Vec<(Version, PathBuf)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let version = |path: &Path| {
        let version = path.file_name()?.to_str()?.strip_prefix(own_name(kind))?.strip_prefix('-')?;
        Some(Version::new(version)).filter(Version::is_plain)
    };
    entries.filter_map(|entry| Some((version(&entry.path())?, entry.path()))).collect()
}

fn newest(folder: &Path, kind: Kind) -> Option<(Version, PathBuf)> {
    versions(folder, kind).into_iter().max_by(|(a, _), (b, _)| a.cmp(b))
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    Some(Stamp(metadata.len(), metadata.modified().ok()))
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    let may_run = rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok();
    #[cfg(not(unix))]
    let may_run = true;
    may_run && path.is_file()
}

/// The folders of `PATH`, and those that apps without a terminal do not hear about.
pub fn search_path() -> Vec<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    // Relative ones would depend on where the engine was started.
    let mut folders: Vec<PathBuf> = env::split_paths(&path).filter(|folder| folder.is_absolute()).collect();
    if cfg!(unix) {
        let home = env::home_dir().unwrap_or_default();
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"].map(PathBuf::from));
        folders.extend([".local/bin", ".deno/bin"].map(|folder| home.join(folder)));
    }
    let mut known = Vec::new();
    folders.retain(|folder| {
        !known.contains(folder) && {
            known.push(folder.clone());
            true
        }
    });
    folders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_from_what_programs_say() {
        let version = |kind: Kind, answer: &str| kind.version_in(answer).map(|version| version.0);
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(version(Kind::YtDlp, "2026.12.12\n"), some("2026.12.12"));
        assert_eq!(version(Kind::Ffmpeg, "ffmpeg version n8.1.2 Copyright (c)\nbuilt with"), some("n8.1.2"));
        assert_eq!(version(Kind::Ffmpeg, "ffmpeg version N-1234-gabc Copyright"), some("N-1234-gabc"));
        assert_eq!(version(Kind::Deno, "deno 2.9.8 (stable, release)\nv8 15.0"), some("2.9.8"));
        assert_eq!(version(Kind::Node, "v24.1.0\n"), some("24.1.0"));
        assert_eq!(version(Kind::QuickJs, "QuickJS-ng version 0.19.0\nusage: qjs"), some("0.19.0"));
        // Bellard's own, far too slow for this.
        assert_eq!(version(Kind::QuickJs, "QuickJS version 2025-09-13\nusage: qjs"), None);
        assert_eq!(version(Kind::YtDlp, "Traceback (most recent call last):"), None);
        assert_eq!(version(Kind::YtDlp, ""), None);
        let complaint = "/tools/yt-dlp-2026.12.12/yt-dlp: /lib/libc.so.6: version `GLIBC_2.38' not found";
        assert_eq!(version(Kind::YtDlp, complaint), None);
    }

    #[test]
    fn the_newest_of_our_own() {
        let root = tempfile::tempdir().unwrap();
        for name in
            ["yt-dlp-2026.9.30", "yt-dlp-2026.12.12", ".new-yt-dlp-2027.1.1", "ffmpeg-8.1.2-2", "yt-dlp-"]
        {
            fs::create_dir(root.path().join(name)).unwrap();
        }
        let (version, path) = newest(root.path(), Kind::YtDlp).unwrap();
        assert_eq!((version.0.as_str(), path), ("2026.12.12", root.path().join("yt-dlp-2026.12.12")));
        assert!(newest(root.path(), Kind::QuickJs).is_none());
        assert!(newest(&root.path().join("missing"), Kind::YtDlp).is_none());
    }

    #[test]
    fn what_is_in_use_stays() {
        let root = tempfile::tempdir().unwrap();
        let folders =
            ["yt-dlp-2026.9.30", "yt-dlp-2026.12.12", "ffmpeg-8.1.2-2"].map(|name| root.path().join(name));
        folders.iter().for_each(|folder| fs::create_dir(folder).unwrap());
        let programs = Programs::new(&Options::default());
        let lease = programs.lease(&folders[0]);
        assert!(!programs.delete(root.path(), true).unwrap());
        assert!(folders.iter().all(|folder| folder.exists()));
        drop(lease);
        assert!(programs.delete(root.path(), true).unwrap());
        assert_eq!(folders.each_ref().map(|folder| folder.exists()), [false, true, true]);
        assert!(programs.delete(root.path(), false).unwrap());
        assert!(!folders[1].exists() && !folders[2].exists());
    }
}
