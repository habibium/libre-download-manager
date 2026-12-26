//! What the settings want from the computer: staying awake, sleeping, starting this engine at login.

#[cfg_attr(target_os = "macos", path = "system/macos.rs")]
#[cfg_attr(windows, path = "system/windows.rs")]
#[cfg_attr(not(any(target_os = "macos", windows)), path = "system/linux.rs")]
mod platform;

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use std::{env, io};

use ldm_engine::Engine;
use ldm_engine::types::WhenDone;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep, timeout_at};

pub use platform::Own;

/// Progress arrives many times a second, and nothing here is that urgent.
const PAUSE: Duration = Duration::from_secs(1);
/// Between two downloads, the computer need not think about sleeping.
const GRACE: Duration = Duration::from_secs(10);

/// Replaced for engines that somebody tries out, and in tests. All calls may block for a moment.
pub trait Computer: Send + Sync + 'static {
    /// No sleep as long as the result exists.
    fn keep_awake(&self) -> io::Result<Box<dyn Any + Send>>;

    /// Also puts an entry right that leads to where the program was before.
    fn start_at_login(&self, is_wanted: bool) -> io::Result<()>;

    /// The user has chosen this for later, and is still there to answer questions of the system.
    fn prepare(&self, _action: WhenDone) {}

    fn carry_out(&self, action: WhenDone) -> io::Result<()>;
}

/// An engine with a state of its own is a test or a script. It must not turn off anybody's computer.
pub struct Isolated;

impl Computer for Isolated {
    fn keep_awake(&self) -> io::Result<Box<dyn Any + Send>> {
        Ok(Box::new(()))
    }

    fn start_at_login(&self, _: bool) -> io::Result<()> {
        Ok(())
    }

    fn carry_out(&self, action: WhenDone) -> io::Result<()> {
        eprintln!(
            "everything is done, but with a state of its own, this engine leaves the computer on: {action:?}"
        );
        Ok(())
    }
}

/// Runs as long as the engine.
pub async fn run(engine: Engine, computer: Arc<dyn Computer>) {
    let (_, mut events) = engine.subscribe();
    let mut starts_at_login = None;
    let mut prepared = WhenDone::Nothing;
    let mut awake = None;
    let mut last_needed = Instant::now();
    loop {
        let settings = engine.settings();
        if starts_at_login.replace(settings.start_at_login) != Some(settings.start_at_login) {
            let wanted = settings.start_at_login;
            let result = call(&computer, move |computer| computer.start_at_login(wanted)).await;
            report("cannot change what starts at login", result);
        }

        let is_needed = settings.keep_awake && engine.is_running();
        if is_needed {
            last_needed = Instant::now();
            if awake.is_none() {
                // Tried only once for as long as something runs.
                let result = call(&computer, |computer| computer.keep_awake()).await;
                awake = Some(report("cannot keep the computer awake", result));
            }
        } else if !settings.keep_awake || last_needed.elapsed() >= GRACE {
            awake = None;
        }

        let status = engine.status();
        if status.when_done != prepared {
            prepared = status.when_done;
            let action = status.when_done;
            let _ = call(&computer, move |computer| {
                computer.prepare(action);
                Ok(())
            })
            .await;
        }
        if let Some(action) = engine.take_when_done() {
            engine.save().await;
            // It would keep us from sleeping, too.
            awake = None;
            let result = call(&computer, move |computer| computer.carry_out(action)).await;
            report("cannot do what was planned for the end", result);
        }

        let next = Instant::now() + PAUSE;
        let has_to_look = status.when_done_at.is_some() || awake.is_some() && !is_needed;
        tokio::select! {
            event = events.recv() => {
                if matches!(event, Err(RecvError::Closed)) {
                    return;
                }
                // All others that come in the meantime count together with this one.
                while !matches!(timeout_at(next, events.recv()).await, Err(_) | Ok(Err(RecvError::Closed))) {}
            }
            () = sleep(PAUSE), if has_to_look => {}
        }
    }
}

async fn call<T: Send + 'static>(
    computer: &Arc<dyn Computer>,
    work: impl FnOnce(&dyn Computer) -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let computer = computer.clone();
    spawn_blocking(move || work(&*computer)).await.unwrap_or_else(|error| Err(io::Error::other(error)))
}

fn report<T>(what: &str, result: io::Result<T>) -> Option<T> {
    result.inspect_err(|error| eprintln!("{what}: {error}")).ok()
}

/// The program that is to start at login, unless it is only there for the moment.
fn permanent_program() -> io::Result<PathBuf> {
    let program = env::current_exe()?;
    if is_permanent(&program) {
        return Ok(program);
    }
    Err(io::Error::other(format!("{} is not where a program is installed", program.display())))
}

fn is_permanent(program: &Path) -> bool {
    let is_temporary = [env::temp_dir(), "/tmp".into(), "/var/tmp".into(), "/Volumes".into()]
        .iter()
        .any(|folder| program.starts_with(folder));
    let is_translocated = program.components().any(|part| part.as_os_str() == "AppTranslocation");
    // Cargo marks its folder with this file.
    let is_built = program.ancestors().skip(1).any(|folder| folder.join("CACHEDIR.TAG").exists());
    !is_temporary && !is_translocated && !is_built
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use ldm_engine::types::{AddRequest, SettingsPatch};
    use ldm_engine::{EngineConfig, PlanTiming};
    use ldm_testserver::{Resource, TestServer, content_for};

    use super::*;

    #[derive(Default)]
    struct Pretender {
        awake: Arc<AtomicUsize>,
        logins: Mutex<Vec<bool>>,
        actions: Mutex<Vec<(&'static str, WhenDone, usize)>>,
    }

    struct Awake(Arc<AtomicUsize>);

    impl Drop for Awake {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
    }

    impl Computer for Pretender {
        fn keep_awake(&self) -> io::Result<Box<dyn Any + Send>> {
            self.awake.fetch_add(1, Ordering::Relaxed);
            Ok(Box::new(Awake(self.awake.clone())))
        }

        fn start_at_login(&self, is_wanted: bool) -> io::Result<()> {
            self.logins.lock().unwrap().push(is_wanted);
            Ok(())
        }

        fn prepare(&self, action: WhenDone) {
            self.actions.lock().unwrap().push(("prepare", action, self.awake.load(Ordering::Relaxed)));
        }

        fn carry_out(&self, action: WhenDone) -> io::Result<()> {
            self.actions.lock().unwrap().push(("do", action, self.awake.load(Ordering::Relaxed)));
            Ok(())
        }
    }

    async fn eventually(what: &str, condition: impl Fn() -> bool) {
        let start = Instant::now();
        while !condition() {
            assert!(start.elapsed() < Duration::from_secs(30), "waited in vain for {what}");
            sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn follows_the_engine() {
        let folder = tempfile::tempdir().unwrap();
        let mut config = EngineConfig::new(folder.path().join("state"), folder.path().join("downloads"));
        config.plan_timing =
            PlanTiming { countdown: Duration::from_secs(2), check: Duration::from_millis(100) };
        let engine = Engine::open(config).await.unwrap();
        let computer = Arc::new(Pretender::default());
        tokio::spawn(run(engine.clone(), computer.clone()));
        let is_awake = || computer.awake.load(Ordering::Relaxed) == 1;

        let server = TestServer::start().await;
        let slow = Resource::new(content_for("/a.bin", 4_000_000)).throttle(100_000);
        let file = server.mount("/a.bin", slow);
        engine.add(AddRequest::new(file.url())).await.unwrap();
        eventually("somebody to stay awake", is_awake).await;
        let patch =
            SettingsPatch { keep_awake: Some(false), start_at_login: Some(true), ..SettingsPatch::default() };
        engine.update_settings(patch.clone()).await.unwrap();
        eventually("the end of that", || !is_awake()).await;
        engine.update_settings(SettingsPatch { keep_awake: Some(true), ..patch }).await.unwrap();
        eventually("somebody to stay awake", is_awake).await;
        assert_eq!(*computer.logins.lock().unwrap(), [false, true]);

        engine.set_when_done(WhenDone::Sleep);
        eventually("the preparation", || !computer.actions.lock().unwrap().is_empty()).await;
        file.update(|resource| resource.throttle = 0);
        eventually("the action", || computer.actions.lock().unwrap().len() > 2).await;
        // Nobody keeps the computer awake at that moment.
        let expected = [("prepare", WhenDone::Sleep, 1), ("do", WhenDone::Sleep, 0)];
        assert_eq!(computer.actions.lock().unwrap()[..2], expected);
        assert!(!engine.is_busy());
        sleep(Duration::from_secs(3)).await;
        let actions = computer.actions.lock().unwrap();
        assert_eq!(actions.iter().filter(|(what, ..)| *what == "do").count(), 1);
    }

    #[test]
    fn places_of_programs() {
        assert!(!is_permanent(&env::current_exe().unwrap()));
        assert!(!is_permanent(&env::temp_dir().join("x/ldmd")));
        for (path, expected) in [
            ("/usr/bin/ldmd", true),
            ("/home/ada/.local/bin/ldmd", true),
            ("/Applications/Libre Download Manager.app/Contents/MacOS/ldmd", true),
            ("/Volumes/Libre Download Manager/X.app/Contents/MacOS/ldmd", false),
            ("/private/var/folders/x/AppTranslocation/1/d/X.app/Contents/MacOS/ldmd", false),
        ] {
            assert_eq!(is_permanent(Path::new(path)), expected, "{path}");
        }
    }
}
