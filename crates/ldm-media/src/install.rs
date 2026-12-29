//! Fetches our own copies of the programs, and renews them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use std::{fs, io};

use ldm_engine::types::ToolOrigin;
use ldm_engine::{MediaContext, files};
use tokio::task::{JoinHandle, spawn_blocking};

use crate::Options;
use crate::catalogue::{
    FFMPEG_VERSION, Pinned, QUICKJS_VERSION, Release, Target, YT_DLP_CHECKSUMS, YT_DLP_PORTABLE, checksum_of,
};
use crate::fetch;
use crate::programs::{Kit, Programs, own_program_of};
use crate::unpack::unzip;
use crate::version::Version;

/// Begins the names of what is not complete yet.
const NEW: &str = ".new-";
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// Between two attempts to cure a site with a newer version.
const CURE_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// Files that remember the last time by their own.
const CHECKED: &str = "checked";
const CURED: &str = "cured";
/// For the test and the move at the end.
const DOWNLOAD_PART: f64 = 0.97;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    /// From the address of its releases.
    YtDlp,
    Ffmpeg,
    QuickJs,
}

impl Need {
    fn size(self, is_bundled: bool) -> u64 {
        let target = Target::current();
        match self {
            Self::YtDlp => release(is_bundled).map_or(0, |release| release.size),
            Self::Ffmpeg => target.ffmpeg().first().map_or(0, |file| file.size),
            Self::QuickJs => target.quickjs().first().map_or(0, |file| file.size),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::Ffmpeg => "FFmpeg",
            Self::QuickJs => "QuickJS",
        }
    }
}

fn release(is_bundled: bool) -> Option<Release> {
    if is_bundled { Some(YT_DLP_PORTABLE) } else { Target::current().yt_dlp() }
}

#[derive(Default)]
struct State {
    progress: Option<f64>,
    error: Option<String>,
    task: Option<JoinHandle<()>>,
}

pub struct Installer {
    programs: Arc<Programs>,
    releases: String,
    nightly: String,
    state: Arc<Mutex<State>>,
    /// Two of them would get in each other's way.
    turn: Arc<tokio::sync::Mutex<()>>,
}

impl Drop for Installer {
    fn drop(&mut self) {
        if let Some(task) = self.state.lock().unwrap().task.take() {
            task.abort();
        }
    }
}

/// What is missing, or old as far as that is known without asking anybody.
fn needs(kit: &Kit, programs: &Programs) -> Vec<Need> {
    let mut needs = Vec::new();
    let is_bundled = programs.bundled().is_some();
    let may_fetch = match programs.bundled() {
        Some(bundled) => bundled.updates.is_some(),
        None => Target::current().yt_dlp().is_some(),
    };
    if may_fetch && (kit.yt_dlp.is_none() || kit.has_old_yt_dlp()) {
        needs.push(Need::YtDlp);
    }
    if !is_bundled && kit.ffmpeg.is_none() && !Target::current().ffmpeg().is_empty() {
        needs.push(Need::Ffmpeg);
    }
    if !is_bundled && kit.js.is_none() && !Target::current().quickjs().is_empty() {
        needs.push(Need::QuickJs);
    }
    needs
}

impl Installer {
    pub fn new(programs: Arc<Programs>, options: &Options) -> Self {
        Self {
            programs,
            releases: options.releases.clone(),
            nightly: options.nightly.clone(),
            state: Arc::default(),
            turn: Arc::default(),
        }
    }

    pub fn download_size(&self, kit: &Kit) -> u64 {
        let is_bundled = self.programs.bundled().is_some();
        needs(kit, &self.programs).into_iter().map(|need| need.size(is_bundled)).sum()
    }

    pub fn status(&self) -> (Option<f64>, Option<String>) {
        let state = self.state.lock().unwrap();
        (state.progress, state.error.clone())
    }

    fn job(&self, context: &MediaContext) -> Job {
        Job {
            programs: self.programs.clone(),
            folder: self.programs.folder(&context.state),
            context: context.clone(),
        }
    }

    /// Runs in the background, once at a time.
    pub fn start(&self, context: MediaContext) {
        let mut state = self.state.lock().unwrap();
        if state.progress.is_some() {
            return;
        }
        // Renewing what is there can wait.
        if let Some(task) = state.task.take() {
            task.abort();
        }
        (state.progress, state.error) = (Some(0.0), None);
        let (shared, turn, job) = (self.state.clone(), self.turn.clone(), self.job(&context));
        let releases = self.releases.clone();
        state.task = Some(tokio::spawn(async move {
            let _turn = turn.lock().await;
            let kit = job.programs.kit(&context.state).await;
            let mut needs = needs(&kit, &job.programs);
            let has_own = kit.yt_dlp.is_some_and(|tool| tool.origin != ToolOrigin::System);
            if has_own && !needs.contains(&Need::YtDlp) {
                needs.push(Need::YtDlp);
            }
            let report = |progress: f64| shared.lock().unwrap().progress = Some(progress);
            let result = job.bring(&needs, &releases, &report).await;
            let mut state = shared.lock().unwrap();
            (state.progress, state.error) = (None, result.err());
        }));
    }

    /// Looks for newer versions of our own programs, at most once a day, while others go on using the
    /// ones that are there.
    pub fn keep_current(&self, context: &MediaContext, kit: &Kit) {
        let is_own = |origin: ToolOrigin| origin == ToolOrigin::Own || origin == ToolOrigin::Bundled;
        let origins = [&kit.yt_dlp, &kit.ffmpeg, &kit.js].map(|tool| tool.as_ref().map(|tool| tool.origin));
        let can_renew = self.programs.bundled().is_none_or(|bundled| bundled.updates.is_some());
        if !context.updates || !can_renew || !origins.into_iter().flatten().any(is_own) {
            return;
        }
        let mut state = self.state.lock().unwrap();
        let is_busy = state.task.as_ref().is_some_and(|task| !task.is_finished());
        let job = self.job(context);
        if is_busy || !is_due(&job.folder.join(CHECKED), CHECK_INTERVAL) {
            return;
        }
        let needs: Vec<Need> = [Need::YtDlp, Need::Ffmpeg, Need::QuickJs]
            .into_iter()
            .zip(origins)
            .filter(|(need, origin)| match origin {
                Some(ToolOrigin::Own) => true,
                Some(ToolOrigin::Bundled) => *need == Need::YtDlp,
                _ => false,
            })
            .map(|(need, _)| need)
            .collect();
        let (turn, releases) = (self.turn.clone(), self.releases.clone());
        state.task = Some(tokio::spawn(async move {
            let _turn = turn.lock().await;
            if let Err(error) = job.bring(&needs, &releases, &|_| {}).await {
                eprintln!("cannot renew the programs for videos: {error}");
            }
        }));
    }

    /// A site refuses in a way that a newer yt-dlp may understand. True if there is one now.
    pub async fn cure(&self, context: &MediaContext, kit: &Kit) -> bool {
        let Some(current) = kit.yt_dlp.as_ref().filter(|tool| tool.origin != ToolOrigin::System) else {
            return false;
        };
        let can_renew = self.programs.bundled().is_none_or(|bundled| bundled.updates.is_some());
        if !context.updates || !can_renew {
            return false;
        }
        let _turn = self.turn.lock().await;
        // Somebody else may just have done it.
        let now = self.programs.kit(&context.state).await;
        if now.yt_dlp.is_some_and(|tool| tool.version > current.version) {
            return true;
        }
        let job = self.job(context);
        if !is_due(&job.folder.join(CURED), CURE_INTERVAL) {
            return false;
        }
        job.remember(CURED).await;
        for releases in [&self.nightly, &self.releases] {
            match job.renew_yt_dlp(releases, &|_, _| {}).await {
                Ok(true) => return true,
                Ok(false) => {}
                Err(error) => eprintln!("cannot renew yt-dlp: {error}"),
            }
        }
        false
    }

    /// False if a program is in use.
    pub async fn remove(&self, context: &MediaContext) -> io::Result<bool> {
        let task = {
            let mut state = self.state.lock().unwrap();
            (state.progress, state.error) = (None, None);
            state.task.take()
        };
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
        let _turn = self.turn.lock().await;
        let (programs, folder) = (self.programs.clone(), self.programs.folder(&context.state));
        spawn_blocking(move || {
            clean(&folder);
            for mark in [CHECKED, CURED] {
                let _ = fs::remove_file(folder.join(mark));
            }
            programs.delete(&folder, false)
        })
        .await
        .map_err(io::Error::other)?
    }
}

/// Deletes what was not completed. Blocks.
pub fn clean(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(NEW) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn is_due(mark: &Path, interval: Duration) -> bool {
    let last = fs::metadata(mark).and_then(|mark| mark.modified()).ok();
    last.is_none_or(|last| match SystemTime::now().duration_since(last) {
        Ok(age) => age >= interval,
        // A clock that was wrong must not stop this for years.
        Err(ahead) => ahead.duration() >= interval,
    })
}

struct Job {
    programs: Arc<Programs>,
    folder: PathBuf,
    context: MediaContext,
}

impl Job {
    async fn bring(
        &self,
        needs: &[Need],
        releases: &str,
        report: &(dyn Fn(f64) + Send + Sync),
    ) -> Result<(), String> {
        let is_bundled = self.programs.bundled().is_some();
        let all: u64 = needs.iter().map(|need| need.size(is_bundled)).sum();
        let mut done = 0;
        for need in needs {
            let size = need.size(is_bundled);
            let progress = |received: u64, total: Option<u64>| {
                let part = received as f64 / total.unwrap_or(size).max(1) as f64;
                let part = part.min(1.0) * DOWNLOAD_PART * size as f64;
                report(((done as f64 + part) / all.max(1) as f64).min(1.0));
            };
            let result = match need {
                Need::YtDlp => self.renew_yt_dlp(releases, &progress).await.map(drop),
                Need::Ffmpeg => {
                    self.bring_single("ffmpeg", FFMPEG_VERSION, Target::current().ffmpeg(), &progress).await
                }
                Need::QuickJs => {
                    let files = Target::current().quickjs();
                    self.bring_single("quickjs", QUICKJS_VERSION, files, &progress).await
                }
            };
            result.map_err(|error| format!("{} could not be fetched: {error}", need.label()))?;
            done += size;
            report(done as f64 / all.max(1) as f64);
        }
        self.remember(CHECKED).await;
        let (programs, folder) = (self.programs.clone(), self.folder.clone());
        let _ = spawn_blocking(move || programs.delete(&folder, true)).await;
        Ok(())
    }

    async fn remember(&self, mark: &str) {
        let path = self.folder.join(mark);
        let _ = spawn_blocking(move || files::write_private(&path, b"")).await;
    }

    /// False if the one that is there is as new.
    async fn renew_yt_dlp(
        &self,
        releases: &str,
        progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    ) -> Result<bool, String> {
        let is_bundled = self.programs.bundled().is_some();
        let release = release(is_bundled).ok_or("there is none for this computer")?;
        let transport = &self.context.transport;
        let latest = format!("{releases}/releases/latest/download/{YT_DLP_CHECKSUMS}");
        let (list, steps) = fetch::text(transport, &latest).await?;
        let version = steps.iter().find_map(|step| tag_in(step)).ok_or("GitHub does not name a release")?;
        let sha256 = checksum_of(release.file, &list).ok_or("the release has no checksum for it")?;
        let known = self.programs.kit(&self.context.state).await.yt_dlp;
        let is_ours = |origin| origin != ToolOrigin::System;
        if known.is_some_and(|tool| is_ours(tool.origin) && tool.version >= version) {
            return Ok(false);
        }
        let url = format!("{releases}/releases/download/{}/{}", version.0, release.file);
        let place = Place::new(&self.folder, "yt-dlp", &version.0).await?;
        let download = place.new.join("download");
        fetch::file(transport, &url, &sha256, &download, progress).await?;
        if is_bundled {
            // Python reads the archive as it is.
            place.settle(&download).await?;
            return Ok(true);
        }
        let content = place.new.join("content");
        let (archive, folder) = (download, content.clone());
        blocking(move || unzip(&archive, &folder)).await?;
        self.check("yt-dlp", &content).await?;
        place.settle(&content).await?;
        Ok(true)
    }

    async fn bring_single(
        &self,
        name: &str,
        version: &str,
        files: &[Pinned],
        progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    ) -> Result<(), String> {
        if self.folder.join(format!("{name}-{version}")).exists() {
            return Ok(());
        }
        let mut result = Err("there is none for this computer".to_owned());
        for file in files {
            let place = Place::new(&self.folder, name, version).await?;
            let content = place.new.join("content");
            let folder = content.clone();
            blocking(move || fs::create_dir(folder)).await?;
            let program = content.join(own_program_of(name));
            fetch::file(&self.context.transport, file.url, file.sha256, &program, progress).await?;
            blocking(move || make_executable(&program)).await?;
            result = self.check(name, &content).await;
            if result.is_ok() {
                return place.settle(&content).await;
            }
        }
        result
    }

    /// Starts it once, before anybody relies on it.
    async fn check(&self, name: &str, content: &Path) -> Result<(), String> {
        let program = content.join(own_program_of(name));
        #[cfg(target_os = "macos")]
        crate::mac::unquarantine(content).await;
        if self.programs.starts(name, &program).await {
            return Ok(());
        }
        #[cfg(target_os = "macos")]
        if crate::mac::sign(&program).await && self.programs.starts(name, &program).await {
            return Ok(());
        }
        Err("it does not start on this computer".to_owned())
    }
}

/// A folder for something new, which disappears unless it is completed.
struct Place {
    new: PathBuf,
    target: PathBuf,
}

impl Place {
    async fn new(folder: &Path, name: &str, version: &str) -> Result<Self, String> {
        let new = folder.join(format!("{NEW}{name}-{version}"));
        let target = folder.join(format!("{name}-{version}"));
        let (folder, path) = (folder.to_owned(), new.clone());
        blocking(move || {
            fs::create_dir_all(folder)?;
            // Of an attempt that was cancelled just now.
            let _ = fs::remove_dir_all(&path);
            fs::create_dir(path)
        })
        .await?;
        Ok(Self { new, target })
    }

    /// Moves `content` to where it is found, in one step.
    async fn settle(self, content: &Path) -> Result<(), String> {
        let (content, target) = (content.to_owned(), self.target.clone());
        blocking(move || {
            // One that does not start any more, or it would not have been fetched.
            if target.is_dir() {
                fs::remove_dir_all(&target)?;
            }
            fs::rename(&content, &target)?;
            files::sync_parent(&target)
        })
        .await
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.new);
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, String> {
    match spawn_blocking(work).await {
        Ok(result) => result.map_err(|error| match error.kind() {
            io::ErrorKind::StorageFull => files::disk_error(&error),
            _ => format!("cannot save it: {error}"),
        }),
        Err(_) => Err("internal error".to_owned()),
    }
}

fn make_executable(program: &Path) -> io::Result<()> {
    let file = fs::OpenOptions::new().write(true).open(program)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    files::sync(&file)
}

/// The version in `…/releases/download/2026.12.12/file`.
fn tag_in(url: &str) -> Option<Version> {
    let (_, rest) = url.split_once("/releases/download/")?;
    Some(Version::new(rest.split('/').next()?)).filter(Version::is_plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_behind_the_latest() {
        let tag = |url: &str| tag_in(url).map(|version| version.0);
        assert_eq!(
            tag("https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS").as_deref(),
            Some("2026.12.12")
        );
        assert_eq!(tag("https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS"), None);
        assert_eq!(tag("https://evil.example/releases/download/../x"), None);
    }

    /// For whoever changes the catalogue: fetches the files for all computers, about 700 MB from GitHub.
    #[tokio::test]
    #[ignore = "asks GitHub for a lot"]
    async fn everything_in_the_catalogue() {
        use crate::catalogue::{YT_DLP, YT_DLP_NIGHTLY, tests::TARGETS};

        let transport: Arc<dyn ldm_engine::Transport> = Arc::new(ldm_engine::HttpTransport::new());
        let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let path = root.path().join("file");
        let mut known = std::collections::BTreeSet::new();
        for file in TARGETS.iter().flat_map(|target| target.ffmpeg().iter().chain(target.quickjs())) {
            if known.insert(file.url) {
                fetch::file(&transport, file.url, file.sha256, &path, &|_, _| {}).await.expect(file.url);
                assert_eq!(fs::metadata(&path).unwrap().len(), file.size, "{}", file.url);
                fs::remove_file(&path).unwrap();
            }
        }
        for project in [YT_DLP, YT_DLP_NIGHTLY] {
            let latest = format!("{project}/releases/latest/download/{YT_DLP_CHECKSUMS}");
            let (list, steps) = fetch::text(&transport, &latest).await.unwrap();
            let version = steps.iter().find_map(|step| tag_in(step)).unwrap();
            let releases = TARGETS.iter().filter_map(|target| target.yt_dlp()).chain([YT_DLP_PORTABLE]);
            for release in releases.filter(|release| known.insert(release.file) || project != YT_DLP) {
                let sha256 = checksum_of(release.file, &list).expect(release.file);
                if project != YT_DLP {
                    continue;
                }
                let url = format!("{project}/releases/download/{}/{}", version.0, release.file);
                fetch::file(&transport, &url, &sha256, &path, &|_, _| {}).await.expect(&url);
                if release != YT_DLP_PORTABLE {
                    let folder = root.path().join("content");
                    unzip(&path, &folder).unwrap();
                    assert!(folder.join(release.program).is_file(), "{url}");
                    fs::remove_dir_all(folder).unwrap();
                }
                fs::remove_file(&path).unwrap();
            }
        }
    }

    #[test]
    fn once_in_a_while() {
        let root = tempfile::tempdir().unwrap();
        let mark = root.path().join(CHECKED);
        assert!(is_due(&mark, CHECK_INTERVAL));
        let file = fs::File::create(&mark).unwrap();
        assert!(!is_due(&mark, CHECK_INTERVAL));
        file.set_modified(SystemTime::now() - CHECK_INTERVAL).unwrap();
        assert!(is_due(&mark, CHECK_INTERVAL));
        // A clock that was wrong, or is wrong now.
        file.set_modified(SystemTime::now() + 365 * CHECK_INTERVAL).unwrap();
        assert!(is_due(&mark, CHECK_INTERVAL));
    }
}
