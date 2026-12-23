//! Talks to the background engine without ever blocking the main loop.
//!
//! Each kind of work has a connection and a thread of its own: events, commands, what the visible views
//! ask for every second, and adding downloads, which may have to wait for a slow server.

use std::cell::OnceCell;
use std::io::ErrorKind::{BrokenPipe, ConnectionRefused, ConnectionReset, NotFound, WouldBlock};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use ldm_ipc::protocol::{
    Add, Empty, EngineInfo, Info, InspectParams, InspectTorrent, Method, PROTOCOL_VERSION, Shutdown,
    error_code,
};
use ldm_ipc::types::{AddRequest, DownloadInfo, TorrentPreview};
use ldm_ipc::{Client, Error, Notification, Paths};

const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(30);
/// A connection that lasted this long was healthy, so the backoff starts over.
const HEALTHY: Duration = Duration::from_secs(10);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// How often to look whether somebody else has started the engine again.
const RETURN_POLL: Duration = Duration::from_secs(3);
/// Long enough to remove a few hundred downloads.
const EXIT_GRACE: Duration = Duration::from_secs(5);

pub enum Message {
    Notification(Box<Notification>),
    /// Trying again by itself; the text is fit for the user.
    Lost(String),
    /// Stopped on purpose, for example by `ldm stop`. Only `retry_now` starts it again.
    Stopped,
}

pub struct Engine {
    paths: Paths,
    commands: OnceCell<Worker>,
    questions: OnceCell<Worker>,
    adds: OnceCell<Worker>,
    retry: mpsc::Sender<()>,
    stop_requested: Arc<AtomicBool>,
}

impl Engine {
    /// Connects in the background, starting the engine if necessary.
    pub fn start() -> (Self, Receiver<Message>) {
        let paths = Paths::from_env();
        // Bounded: when the UI falls behind, the engine notices and sends a new snapshot.
        let (messages, receiver) = async_channel::bounded(256);
        let (retry, wake) = mpsc::channel();
        let stop_requested = Arc::new(AtomicBool::new(false));
        spawn("engine-events", {
            let (paths, stop_requested) = (paths.clone(), stop_requested.clone());
            move || follow(&paths, &messages, &wake, &stop_requested)
        });
        let engine = Self {
            paths,
            commands: OnceCell::new(),
            questions: OnceCell::new(),
            adds: OnceCell::new(),
            retry,
            stop_requested,
        };
        (engine, receiver)
    }

    pub fn retry_now(&self) {
        let _ = self.retry.send(());
    }

    pub fn state_dir(&self) -> &Path {
        &self.paths.state_dir
    }

    fn commands(&self) -> &Worker {
        self.commands.get_or_init(|| Worker::spawn("engine-commands", &self.paths, Some(COMMAND_TIMEOUT)))
    }

    /// Errors are ready to be shown to the user.
    pub async fn call<M: Method>(&self, params: M::Params) -> Result<M::Output, String>
    where
        M::Params: Clone + Send + 'static,
        M::Output: Send + 'static,
    {
        self.commands().call::<M>(params).await.map_err(|error| describe(&error))
    }

    /// Nobody waits for the answer, so this also works while the app exits.
    pub fn post<M: Method>(&self, params: M::Params)
    where
        M::Params: Clone + Send + 'static,
    {
        self.commands().post(Box::new(move |connection| {
            let _ = connection.call::<M>(params);
        }));
    }

    /// For views that are kept up to date. Never waits behind a command.
    pub async fn ask<M: Method>(&self, params: M::Params) -> Result<M::Output, String>
    where
        M::Params: Clone + Send + 'static,
        M::Output: Send + 'static,
    {
        let worker = self
            .questions
            .get_or_init(|| Worker::spawn("engine-questions", &self.paths, Some(COMMAND_TIMEOUT)));
        worker.call::<M>(params).await.map_err(|error| describe(&error))
    }

    pub async fn add(&self, request: AddRequest) -> Result<DownloadInfo, String> {
        let worker = self.adds.get_or_init(|| Worker::spawn("engine-adds", &self.paths, None));
        worker.call::<Add>(request).await.map_err(|error| describe(&error))
    }

    /// Takes as long as other people need to answer, so it has a connection of its own.
    pub async fn inspect(&self, torrent: InspectParams) -> Result<TorrentPreview, String> {
        let worker = Worker::spawn("engine-inspection", &self.paths, None);
        worker.call::<InspectTorrent>(torrent).await.map_err(|error| describe(&error))
    }

    /// Stops the engine and keeps it stopped.
    pub async fn shut_down(&self) -> Result<(), String> {
        self.stop_requested.store(true, Ordering::Relaxed);
        match self.commands().call::<Shutdown>(Empty {}).await {
            Err(error) if !is_gone(&error) => {
                self.stop_requested.store(false, Ordering::Relaxed);
                Err(describe(&error))
            }
            _ => Ok(()),
        }
    }

    /// Gives commands sent just before the app exits a moment to reach the engine.
    pub fn finish(&self) {
        for worker in [self.commands.get(), self.adds.get()].into_iter().flatten() {
            worker.finish();
        }
    }
}

fn follow(paths: &Paths, messages: &Sender<Message>, wake: &mpsc::Receiver<()>, stop_requested: &AtomicBool) {
    let mut delay = FIRST_RETRY;
    while !stop_requested.load(Ordering::Relaxed) {
        let started = Instant::now();
        let error = match forward_events(paths, messages) {
            Ok(Ended::Unheard) => return,
            Ok(Ended::Stopped) => {
                if stop_requested.load(Ordering::Relaxed)
                    || messages.send_blocking(Message::Stopped).is_err()
                    || !wait_for_return(paths, wake)
                {
                    return;
                }
                delay = FIRST_RETRY;
                continue;
            }
            Err(error) => error,
        };
        if stop_requested.load(Ordering::Relaxed)
            || messages.send_blocking(Message::Lost(describe_loss(&error))).is_err()
        {
            return;
        }
        if started.elapsed() > HEALTHY {
            delay = FIRST_RETRY;
        }
        match wake.recv_timeout(delay) {
            Ok(()) => delay = FIRST_RETRY,
            Err(mpsc::RecvTimeoutError::Timeout) => delay = (delay * 2).min(LAST_RETRY),
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Returns false if the app is about to exit.
fn wait_for_return(paths: &Paths, wake: &mpsc::Receiver<()>) -> bool {
    loop {
        match wake.recv_timeout(RETURN_POLL) {
            Ok(()) => return true,
            Err(mpsc::RecvTimeoutError::Timeout) if Client::connect(&paths.socket).is_ok() => return true,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
}

enum Ended {
    /// The app is about to exit.
    Unheard,
    Stopped,
}

fn forward_events(paths: &Paths, messages: &Sender<Message>) -> Result<Ended, Error> {
    let mut client = Client::connect_or_start(paths)?;
    check_protocol(&client.call::<Info>(Empty {})?)?;
    let mut events = client.subscribe()?;
    loop {
        match events.wait()? {
            Notification::Shutdown => return Ok(Ended::Stopped),
            notification => {
                if messages.send_blocking(Message::Notification(Box::new(notification))).is_err() {
                    return Ok(Ended::Unheard);
                }
            }
        }
    }
}

fn check_protocol(engine: &EngineInfo) -> Result<(), Error> {
    if engine.protocol == PROTOCOL_VERSION {
        return Ok(());
    }
    Err(Error::Protocol(format!(
        "version {} is still running and does not match this app. Choose “Quit and Stop Downloads” and start the app again",
        engine.version
    )))
}

struct Connection {
    paths: Paths,
    timeout: Option<Duration>,
    client: Option<Client>,
}

impl Connection {
    fn call<M: Method>(&mut self, params: M::Params) -> Result<M::Output, Error>
    where
        M::Params: Clone,
    {
        // An idle connection only turns out to be dead when it is used. The engine was
        // restarted since then, so ask the new one.
        if self.client.is_some() {
            match self.call_once::<M>(params.clone()) {
                Err(error) if is_gone(&error) => {}
                result => return result,
            }
        }
        self.call_once::<M>(params)
    }

    fn call_once<M: Method>(&mut self, params: M::Params) -> Result<M::Output, Error> {
        let client = match &mut self.client {
            Some(client) => client,
            None => {
                let client = Client::connect(&self.paths.socket)?;
                client.set_timeout(self.timeout)?;
                self.client.insert(client)
            }
        };
        let result = client.call::<M>(params);
        if !matches!(result, Ok(_) | Err(Error::Rpc(_))) {
            // A late answer would be mistaken for the answer to the next call.
            self.client = None;
        }
        result
    }
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

struct Worker {
    jobs: async_channel::Sender<Job>,
    finished: mpsc::Receiver<()>,
}

impl Worker {
    fn spawn(name: &str, paths: &Paths, timeout: Option<Duration>) -> Self {
        let (jobs, queue) = async_channel::unbounded::<Job>();
        let (done, finished) = mpsc::channel();
        let mut connection = Connection { paths: paths.clone(), timeout, client: None };
        spawn(name, move || {
            while let Ok(job) = queue.recv_blocking() {
                job(&mut connection);
            }
            let _ = done.send(());
        });
        Self { jobs, finished }
    }

    async fn call<M: Method>(&self, params: M::Params) -> Result<M::Output, Error>
    where
        M::Params: Clone + Send + 'static,
        M::Output: Send + 'static,
    {
        let (answer, result) = async_channel::bounded(1);
        let job: Job = Box::new(move |connection| {
            let _ = answer.send_blocking(connection.call::<M>(params));
        });
        self.jobs.send(job).await.map_err(|_| Error::Disconnected)?;
        result.recv().await.unwrap_or(Err(Error::Disconnected))
    }

    fn post(&self, job: Job) {
        // Only fails when the app has exited.
        let _ = self.jobs.try_send(job);
    }

    fn finish(&self) {
        self.jobs.close();
        let _ = self.finished.recv_timeout(EXIT_GRACE);
    }
}

fn spawn(name: &str, body: impl FnOnce() + Send + 'static) {
    thread::Builder::new().name(name.into()).spawn(body).expect("the system can start a thread");
}

fn describe_loss(error: &Error) -> String {
    if is_gone(error) { "Reconnecting to the download engine…".into() } else { describe(error) }
}

fn describe(error: &Error) -> String {
    let text = match error {
        Error::Io(error) if matches!(error.kind(), ConnectionRefused | NotFound) => {
            "the download engine is not running".into()
        }
        Error::Io(error) if error.kind() == WouldBlock => "the download engine does not answer".into(),
        Error::Rpc(error) if error.code == error_code::METHOD_NOT_FOUND => {
            "this version of the download engine cannot do that yet".into()
        }
        error => error.to_string(),
    };
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn is_gone(error: &Error) -> bool {
    match error {
        Error::Disconnected => true,
        Error::Io(error) => {
            matches!(error.kind(), ConnectionRefused | NotFound | BrokenPipe | ConnectionReset)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use ldm_ipc::protocol::RpcError;

    use super::*;

    #[test]
    fn errors_read_like_sentences() {
        let refused = Error::Io(std::io::ErrorKind::ConnectionRefused.into());
        assert_eq!(describe(&refused), "The download engine is not running");
        assert_eq!(describe(&Error::Disconnected), "The download engine closed the connection");
        let unknown = RpcError { code: error_code::METHOD_NOT_FOUND, message: "unknown method".into() };
        assert_eq!(describe(&Error::Rpc(unknown)), "This version of the download engine cannot do that yet");
    }

    #[test]
    fn a_lost_connection_is_announced_as_temporary() {
        assert!(describe_loss(&Error::Disconnected).starts_with("Reconnecting"));
        let broken = Error::CannotStart("ldmd: not found".into());
        assert_eq!(describe_loss(&broken), "Cannot start the download engine: ldmd: not found");
    }

    #[test]
    fn a_slow_engine_is_not_gone() {
        assert!(is_gone(&Error::Io(BrokenPipe.into())));
        assert!(!is_gone(&Error::Io(WouldBlock.into())));
    }

    #[test]
    fn a_different_protocol_is_refused() {
        let engine = |protocol| EngineInfo { version: "9.9".into(), protocol, pid: 1 };
        assert!(check_protocol(&engine(PROTOCOL_VERSION)).is_ok());
        assert!(check_protocol(&engine(PROTOCOL_VERSION + 1)).is_err());
    }
}
