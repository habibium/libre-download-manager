use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ldm_engine::types::{AddRequest, DownloadId, DownloadInfo, DownloadState, SettingsPatch};
use ldm_engine::{Clock, Engine, EngineConfig, HttpTransport, PlanTiming, SystemClock, Timing, Transport};
use ldm_testserver::{Content, Handle, TestServer};
use tempfile::TempDir;
use tokio::runtime::{Builder, Runtime};
use tokio::time::{sleep, timeout};

pub const KB: u64 = 1000;
pub const MB: u64 = 1000 * KB;
/// Quick, but unlike an unlimited server it does not fill the socket buffers with
/// megabytes that nobody asked for, which would hide what the engine wastes.
pub const FAST: u64 = 10 * MB;

/// For anything that should happen "soon", even on a busy machine.
const PATIENCE: Duration = Duration::from_secs(30);

pub fn run(test: impl Future<Output = ()>) {
    let runtime = new_runtime();
    runtime.block_on(async { timeout(Duration::from_secs(60), test).await.expect("the test hangs") });
    runtime.shutdown_timeout(Duration::from_secs(2));
    ROOTS.take();
}

/// For tests about how long something takes. A busy machine may spoil an attempt, a fault spoils all.
pub fn run_timed(test: impl AsyncFn()) {
    for _ in 0..2 {
        if catch_unwind(AssertUnwindSafe(|| run(test()))).is_ok() {
            return;
        }
        ROOTS.take();
        std::thread::sleep(Duration::from_secs(1));
    }
    run(test());
}

thread_local! {
    /// Outlive the runtime, because a dropped engine may still be writing.
    static ROOTS: RefCell<Vec<TempDir>> = const { RefCell::new(Vec::new()) };
}

/// A folder that is deleted at the end of the test.
pub fn new_root() -> PathBuf {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_owned();
    ROOTS.with_borrow_mut(|roots| roots.push(root));
    path
}

fn new_runtime() -> Runtime {
    Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

pub fn config(root: &Path) -> EngineConfig {
    let mut config = EngineConfig::new(root.join("state"), root.join("downloads"));
    config.timing = Timing {
        response: Duration::from_secs(10),
        stall: Duration::from_millis(1500),
        backoff_base: Duration::from_millis(50),
        backoff_max: Duration::from_millis(500),
        ending: Duration::from_secs(20),
        trial: Duration::from_secs(2),
    };
    config.plan_timing = PlanTiming { check: Duration::from_millis(20), countdown: Duration::from_secs(60) };
    config
}

/// Runs like any other, and can be set.
#[derive(Debug)]
pub struct Watch {
    ahead: AtomicI64,
    offset: AtomicI64,
    /// From when on another offset holds.
    changes: Mutex<Option<(u64, i64)>>,
    stopped_at: AtomicU64,
}

/// Monday, 5 January 2026, 00:00 UTC.
pub const MONDAY: u64 = 1_767_571_200;
pub const MINUTE: u64 = 60;
pub const HOUR: u64 = 60 * MINUTE;

impl Watch {
    pub fn at(time: u64) -> Arc<Self> {
        let watch = Self {
            ahead: AtomicI64::new(0),
            offset: AtomicI64::new(0),
            changes: Mutex::default(),
            stopped_at: AtomicU64::new(0),
        };
        watch.set(time);
        Arc::new(watch)
    }

    pub fn set(&self, time: u64) {
        self.ahead.store(time as i64 - SystemClock.now() as i64, Ordering::Relaxed);
        self.stopped_at.store(0, Ordering::Relaxed);
    }

    /// Stands still from now on.
    pub fn stop_at(&self, time: u64) {
        self.stopped_at.store(time, Ordering::Relaxed);
    }

    pub fn travel(&self, offset: i64) {
        self.offset.store(offset, Ordering::Relaxed);
    }

    pub fn changes_at(&self, time: u64, offset: i64) {
        *self.changes.lock().unwrap() = Some((time, offset));
    }
}

impl Clock for Watch {
    fn now(&self) -> u64 {
        match self.stopped_at.load(Ordering::Relaxed) {
            0 => (SystemClock.now() as i64 + self.ahead.load(Ordering::Relaxed)) as u64,
            time => time,
        }
    }

    fn offset(&self, at: u64) -> i64 {
        match *self.changes.lock().unwrap() {
            Some((from, offset)) if at >= from => offset,
            _ => self.offset.load(Ordering::Relaxed),
        }
    }
}

pub struct Fixture {
    pub server: TestServer,
    pub engine: Engine,
    clock: Arc<dyn Clock>,
    root: PathBuf,
    transport: Arc<dyn Transport>,
    /// Takes the place of `engine` between two runs.
    idle: Engine,
}

impl Fixture {
    pub async fn new() -> Self {
        Self::with(SettingsPatch::default()).await
    }

    pub async fn with(settings: SettingsPatch) -> Self {
        Self::on(TestServer::start().await, Arc::new(HttpTransport::new()), settings).await
    }

    pub async fn on(server: TestServer, transport: Arc<dyn Transport>, settings: SettingsPatch) -> Self {
        Self::on_with(server, transport, settings, Arc::new(SystemClock)).await
    }

    /// With a watch that the test sets.
    pub async fn at(watch: &Arc<Watch>, settings: SettingsPatch) -> Self {
        Self::on_with(TestServer::start().await, Arc::new(HttpTransport::new()), settings, watch.clone())
            .await
    }

    async fn on_with(
        server: TestServer,
        transport: Arc<dyn Transport>,
        settings: SettingsPatch,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let root = new_root();
        fs::create_dir(root.join("downloads")).unwrap();
        let own = EngineConfig { clock: clock.clone(), ..config(&root) };
        let engine = Engine::open_with_transport(own, transport.clone()).await.unwrap();
        engine.update_settings(settings).await.unwrap();
        let idle = Engine::open(config(&new_root())).await.unwrap();
        Self { server, engine, clock, root, transport, idle }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn downloads(&self) -> PathBuf {
        self.root().join("downloads")
    }

    pub fn state_dir(&self) -> PathBuf {
        self.root().join("state")
    }

    /// A regular shutdown followed by a new engine on the same state.
    pub async fn restart(&mut self) {
        self.engine.shutdown().await;
        self.drop_engine();
        self.reopen().await;
    }

    pub fn drop_engine(&mut self) {
        self.engine = self.idle.clone();
    }

    pub async fn reopen(&mut self) {
        let transport = self.transport.clone();
        let config = EngineConfig { clock: self.clock.clone(), ..config(self.root()) };
        self.engine = Engine::open_with_transport(config, transport).await.unwrap();
    }

    pub async fn add(&self, url: impl Into<String>) -> DownloadId {
        self.add_request(AddRequest::new(url)).await
    }

    pub async fn add_request(&self, request: AddRequest) -> DownloadId {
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
        wait_on(&self.engine, id, what, condition).await
    }

    pub async fn state(&self, id: DownloadId, state: DownloadState) -> DownloadInfo {
        self.wait(id, &format!("{state:?}"), |info| info.state == state).await
    }

    pub async fn progress(&self, id: DownloadId, bytes: u64) -> DownloadInfo {
        self.wait(id, &format!("{bytes} bytes"), |info| info.downloaded >= bytes).await
    }

    pub async fn completed(&self, id: DownloadId) -> DownloadInfo {
        completed(&self.engine, id).await
    }

    pub async fn failed(&self, id: DownloadId) -> DownloadInfo {
        let info = self.wait(id, "an end", |info| info.state.is_finished()).await;
        assert_eq!(info.state, DownloadState::Failed, "{info:#?}");
        assert!(info.error.as_deref().is_some_and(|error| !error.is_empty()), "no error message: {info:#?}");
        info
    }

    /// Waits for the download, then checks the file and that nothing else is left beside it.
    pub async fn delivers(&self, id: DownloadId, content: Content) -> DownloadInfo {
        let info = self.completed(id).await;
        content.assert_file(&info.path());
        assert_eq!((info.downloaded, info.total), (content.size, Some(content.size)));
        assert_eq!((info.speed, info.connections, info.error.as_ref()), (0, 0, None));
        assert!(info.finished_at.is_some());
        info
    }

    pub fn files(&self) -> Vec<String> {
        files_in(&self.downloads())
    }
}

/// An engine on a runtime of its own, which can be torn down like a killed process.
pub struct Crashable {
    runtime: Runtime,
    pub engine: Engine,
}

impl Crashable {
    pub async fn open(root: &Path) -> Self {
        Self::open_with(config(root)).await
    }

    pub async fn open_with(config: EngineConfig) -> Self {
        let runtime = new_runtime();
        let engine = runtime.spawn(Engine::open(config)).await.unwrap().unwrap();
        Self { runtime, engine }
    }

    /// Runs on the engine's runtime, so that whatever it spawns dies with it.
    pub async fn add(&self, request: AddRequest) -> DownloadId {
        let engine = self.engine.clone();
        self.runtime.spawn(async move { engine.add(request).await }).await.unwrap().unwrap().id
    }

    pub async fn update_settings(&self, patch: SettingsPatch) {
        let engine = self.engine.clone();
        self.runtime.spawn(async move { engine.update_settings(patch).await }).await.unwrap().unwrap();
    }

    pub async fn crash(self) {
        let Self { runtime, engine } = self;
        tokio::task::spawn_blocking(move || runtime.shutdown_timeout(Duration::from_secs(2))).await.unwrap();
        drop(engine);
    }
}

pub async fn wait_on(
    engine: &Engine,
    id: DownloadId,
    what: &str,
    condition: impl Fn(&DownloadInfo) -> bool,
) -> DownloadInfo {
    let start = Instant::now();
    loop {
        let info = engine.get(id).unwrap();
        if condition(&info) {
            return info;
        }
        assert!(start.elapsed() < PATIENCE, "waited in vain for {what}: {info:#?}");
        sleep(Duration::from_millis(5)).await;
    }
}

pub async fn completed(engine: &Engine, id: DownloadId) -> DownloadInfo {
    let info = wait_on(engine, id, "completion", |info| info.state.is_finished()).await;
    assert_eq!(info.state, DownloadState::Completed, "{info:#?}");
    info
}

pub async fn eventually(what: &str, condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(start.elapsed() < PATIENCE, "waited in vain for {what}");
        sleep(Duration::from_millis(5)).await;
    }
}

pub fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> =
        fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

/// Every file below `dir`.
pub fn tree(dir: &Path) -> BTreeSet<PathBuf> {
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.append(&mut tree(&path));
        } else {
            found.insert(path);
        }
    }
    found
}

/// Bytes that were requested more often than necessary.
#[track_caller]
pub fn assert_little_waste(file: &Handle, allowance: u64) {
    let (sent, size) = (file.sent(), file.content().size);
    assert!(sent <= size + allowance, "sent {sent} bytes for a file of {size}, allowed extra {allowance}");
}

pub fn patch(change: impl FnOnce(&mut SettingsPatch)) -> SettingsPatch {
    let mut patch = SettingsPatch::default();
    change(&mut patch);
    patch
}

pub fn request(url: impl Into<String>, change: impl FnOnce(&mut AddRequest)) -> AddRequest {
    let mut request = AddRequest::new(url);
    change(&mut request);
    request
}

/// This thread and those that it starts from now on work as on a drive that cannot rename without replacing,
/// such as NFS, or NTFS through ntfs-3g: `renameat2` with flags fails there.
#[cfg(all(target_os = "linux", target_pointer_width = "64", target_endian = "little"))]
pub fn use_simple_renaming_only() {
    use libc::*;

    let statement = |code: u32, k: u32| sock_filter { code: code as u16, jt: 0, jf: 0, k };
    let unless = |k: u32, skipped: u8| sock_filter { jf: skipped, ..statement(BPF_JMP | BPF_JEQ | BPF_K, k) };
    let load = |offset: usize| statement(BPF_LD | BPF_W | BPF_ABS, offset as u32);
    let mut rules = [
        load(std::mem::offset_of!(seccomp_data, nr)),
        unless(SYS_renameat2 as u32, 3),
        load(std::mem::offset_of!(seccomp_data, args) + 4 * 8),
        sock_filter { jt: 1, ..unless(0, 0) },
        statement(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EINVAL as u32),
        statement(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
    ];
    let program = sock_fprog { len: rules.len() as u16, filter: rules.as_mut_ptr() };
    // SAFETY: the rules outlive the call, and only concern this thread and its children.
    unsafe {
        assert_eq!(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0);
        assert_eq!(prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &raw const program), 0);
        let nothing = c"/no/such/file".as_ptr();
        assert_eq!(syscall(SYS_renameat2, AT_FDCWD, nothing, AT_FDCWD, nothing, RENAME_NOREPLACE), -1);
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(EINVAL));
    }
}
