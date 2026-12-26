use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ldm_engine::types::{
    AddRequest, Cookie, DownloadId, DownloadInfo, DownloadState, MediaFormat, MediaRequest, SettingsPatch,
};
use ldm_engine::{Engine, EngineConfig, HttpTransport, Timing};
use ldm_media::{Client, Options, Patience};
use serde_json::Value;
use tempfile::TempDir;
use tokio::runtime::{Builder, Runtime};
use tokio::time::{sleep, timeout};
use url::Url;

const PATIENCE: Duration = Duration::from_secs(30);

pub fn run(test: impl Future<Output = ()>) {
    let runtime = new_runtime();
    runtime.block_on(async { timeout(Duration::from_secs(60), test).await.expect("the test hangs") });
    runtime.shutdown_timeout(Duration::from_secs(2));
    ROOTS.take();
}

pub fn new_runtime() -> Runtime {
    Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

thread_local! {
    /// Outlive the runtime, because a dropped engine may still be writing.
    static ROOTS: RefCell<Vec<TempDir>> = const { RefCell::new(Vec::new()) };
}

pub fn new_root() -> PathBuf {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_owned();
    ROOTS.with_borrow_mut(|roots| roots.push(root));
    path
}

/// The fake under the names of these programs.
pub fn install_fakes(folder: &Path, names: &[&str]) {
    fs::create_dir_all(folder).unwrap();
    for name in names {
        let path = folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        #[cfg(unix)]
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_ldm-fake-yt-dlp"), path).unwrap();
        #[cfg(not(unix))]
        fs::copy(env!("CARGO_BIN_EXE_ldm-fake-yt-dlp"), path).unwrap();
    }
}

pub struct Fixture {
    pub engine: Engine,
    pub root: PathBuf,
}

pub fn options(root: &Path) -> Options {
    Options {
        search: vec![root.join("bin")],
        // Nobody may ask GitHub in a test.
        releases: "http://127.0.0.1:9".to_owned(),
        nightly: "http://127.0.0.1:9".to_owned(),
        patience: Patience {
            reading: Duration::from_secs(20),
            inspecting: Duration::from_secs(20),
            loading: Duration::from_secs(20),
            processing: Duration::from_secs(20),
            ending: Duration::from_secs(5),
        },
        ..Options::default()
    }
}

pub fn config(root: &Path, options: Options) -> EngineConfig {
    let mut config = EngineConfig::new(root.join("state"), root.join("downloads"));
    config.timing = Timing {
        backoff_base: Duration::from_millis(50),
        backoff_max: Duration::from_millis(200),
        ..Timing::default()
    };
    config.media = Some(Arc::new(Client::new(options)));
    config
}

impl Fixture {
    pub async fn new() -> Self {
        Self::with(|_| {}).await
    }

    pub async fn with(change: impl FnOnce(&mut Options)) -> Self {
        let root = new_root();
        install_fakes(&root.join("bin"), &["yt-dlp", "ffmpeg", "qjs"]);
        fs::create_dir(root.join("downloads")).unwrap();
        let mut options = options(&root);
        change(&mut options);
        let transport = Arc::new(HttpTransport::new());
        let engine = Engine::open_with_transport(config(&root, options), transport).await.unwrap();
        Self { engine, root }
    }

    pub async fn restart(&mut self) {
        self.engine.shutdown().await;
        self.engine = Engine::open(config(&self.root, options(&self.root))).await.unwrap();
    }

    pub async fn settings(&self, change: impl FnOnce(&mut SettingsPatch)) {
        let mut patch = SettingsPatch::default();
        change(&mut patch);
        self.engine.update_settings(patch).await.unwrap();
    }

    pub async fn add(&self, url: String) -> DownloadId {
        self.request(url, |_| {}).await
    }

    pub async fn request(&self, url: String, change: impl FnOnce(&mut AddRequest)) -> DownloadId {
        let mut request = AddRequest { media: Some(MediaRequest::default()), ..AddRequest::new(url) };
        change(&mut request);
        self.engine.add(request).await.unwrap().id
    }

    pub fn get(&self, id: DownloadId) -> DownloadInfo {
        self.engine.get(id).unwrap()
    }

    pub async fn wait(
        &self,
        id: DownloadId,
        what: &str,
        condition: impl Fn(&DownloadInfo) -> bool,
    ) -> DownloadInfo {
        let start = Instant::now();
        loop {
            let info = self.get(id);
            if condition(&info) {
                return info;
            }
            assert!(start.elapsed() < PATIENCE, "waited in vain for {what}: {info:#?}");
            sleep(Duration::from_millis(5)).await;
        }
    }

    pub async fn progress(&self, id: DownloadId, bytes: u64) -> DownloadInfo {
        self.wait(id, &format!("{bytes} bytes"), |info| info.downloaded >= bytes).await
    }

    pub async fn completed(&self, id: DownloadId) -> DownloadInfo {
        let info = self.wait(id, "completion", |info| info.state.is_finished()).await;
        assert_eq!(info.state, DownloadState::Completed, "{info:#?}");
        info
    }

    pub async fn failed(&self, id: DownloadId) -> String {
        let info = self.wait(id, "an end", |info| info.state.is_finished()).await;
        assert_eq!(info.state, DownloadState::Failed, "{info:#?}");
        info.error.unwrap()
    }

    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    pub fn files(&self) -> Vec<String> {
        files_in(&self.downloads())
    }

    /// What yt-dlp was called with, one after the other.
    pub fn calls(&self) -> Vec<Call> {
        calls_in(&self.root.join("bin"))
    }

    /// Of processes that the fake has started.
    pub fn children(&self) -> Vec<u32> {
        let names = files_in(&self.root.join("bin/calls"));
        names.iter().filter_map(|name| name.strip_prefix("child-")?.parse().ok()).collect()
    }

    /// Where the parts began, as `137-0`.
    pub fn starts(&self) -> Vec<String> {
        let names = files_in(&self.root.join("bin/calls"));
        names.iter().filter_map(|name| name.strip_prefix("start-").map(str::to_owned)).collect()
    }
}

pub fn calls_in(folder: &Path) -> Vec<Call> {
    let folder = folder.join("calls");
    let names = files_in(&folder).into_iter().filter(|name| name.bytes().all(|byte| byte.is_ascii_digit()));
    names
        .map(|name| Call(serde_json::from_str(&fs::read_to_string(folder.join(name)).unwrap()).unwrap()))
        .collect()
}

pub struct Call(pub Value);

impl Call {
    pub fn option(&self, name: &str) -> Option<&str> {
        let arguments = self.0["arguments"].as_array().unwrap();
        let position = arguments.iter().position(|argument| argument == name)?;
        arguments.get(position + 1)?.as_str()
    }

    pub fn cookies(&self) -> Option<&str> {
        self.0["cookies"].as_str()
    }

    pub fn variable(&self, name: &str) -> Option<&str> {
        self.0["environment"][name].as_str()
    }

    pub fn pid(&self) -> u32 {
        self.0["pid"].as_u64().unwrap() as u32
    }
}

pub fn video(wishes: &[(&str, &str)]) -> String {
    Url::parse_with_params("https://fake.example/watch", wishes).unwrap().into()
}

pub fn media(format: MediaFormat) -> MediaRequest {
    MediaRequest { format, ..MediaRequest::default() }
}

pub fn cookie(name: &str, value: &str) -> Cookie {
    Cookie { domain: ".fake.example".into(), name: name.into(), value: value.into(), ..Cookie::default() }
}

/// What the fake sends for a format.
pub fn content(id: &str, start: u64, end: u64) -> Vec<u8> {
    let seed = u64::from(id.bytes().fold(7u8, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte)));
    (start..end).map(|offset| ((offset * 7 + offset / 251 + seed) % 251) as u8).collect()
}

pub fn joined(parts: &[(&str, u64)]) -> Vec<u8> {
    parts.iter().flat_map(|(id, size)| content(id, 0, *size)).collect()
}

pub fn files_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten();
    let mut names: Vec<_> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

pub fn tree(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for name in files_in(folder) {
        let path = folder.join(name);
        if path.is_dir() { found.extend(tree(&path)) } else { found.push(path) }
    }
    found
}

pub async fn eventually(what: &str, condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < PATIENCE, "waited in vain for {what}");
        sleep(Duration::from_millis(5)).await;
    }
}

/// Zombies do not count: somebody else has to clear them away.
#[cfg(target_os = "linux")]
pub fn is_alive(pid: u32) -> bool {
    let state = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    state.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with(['Z', 'X']))
}

#[cfg(all(unix, not(target_os = "linux")))]
pub fn is_alive(pid: u32) -> bool {
    let pid = rustix::process::Pid::from_raw(pid as i32).unwrap();
    rustix::process::test_kill_process(pid).is_ok()
}

#[cfg(windows)]
pub fn is_alive(pid: u32) -> bool {
    ldm_windows::process::Process::open(pid).is_ok_and(|mut process| process.try_wait().unwrap().is_none())
}
