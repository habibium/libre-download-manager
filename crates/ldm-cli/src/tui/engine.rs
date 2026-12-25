//! Talks to the engine without ever blocking the screen. Every kind of call has a connection and a
//! thread of its own, because some wait for slow servers.

use std::io::ErrorKind::{BrokenPipe, ConnectionRefused, ConnectionReset, NotFound, TimedOut, WouldBlock};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use ldm_ipc::protocol::*;
use ldm_ipc::{Client, Error, Notification, Paths};

use super::Message;
use super::app::{Answer, Command, Order};
use crate::explain;

const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(30);
/// A connection that lasted this long was healthy, so the backoff starts over.
const HEALTHY: Duration = Duration::from_secs(10);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// How often to look whether somebody else has started the engine again.
const RETURN_POLL: Duration = Duration::from_secs(3);
const EXIT_GRACE: Duration = Duration::from_secs(1);

pub struct Engine {
    commands: Worker,
    adds: Worker,
    inspections: Worker,
    views: Worker,
    retry: mpsc::Sender<()>,
}

impl Engine {
    /// Connects in the background, starting the engine if necessary.
    pub fn start(messages: &SyncSender<Message>) -> Self {
        let paths = Paths::from_env();
        let (retry, wake) = mpsc::channel();
        let worker = |name, timeout| Worker::spawn(name, &paths, timeout, messages.clone());
        let engine = Self {
            commands: worker("commands", Some(COMMAND_TIMEOUT)),
            adds: worker("adds", None),
            inspections: worker("inspections", None),
            views: worker("views", Some(COMMAND_TIMEOUT)),
            retry,
        };
        let messages = messages.clone();
        spawn("events", move || follow(&paths, &messages, &wake));
        engine
    }

    /// Hands back what is not for the engine.
    pub fn carry_out(&self, order: Order) -> Option<Order> {
        match order {
            Order::Call(command) => {
                self.commands.run(move |connection| Some(Answer::Done(connection.command(command).err())));
            }
            Order::Add(request) => {
                self.adds.run(move |connection| {
                    Some(Answer::Added(connection.call::<Add>(*request).map(Box::new)))
                });
            }
            Order::Inspect(number, source) => self.inspections.run(move |connection| {
                Some(Answer::Inspected(number, connection.call::<InspectTorrent>(source.into())))
            }),
            Order::Details(id) => self.views.run(move |connection| {
                Some(Answer::Details(id, connection.call::<Details>(Id { id }).map(Box::new)))
            }),
            Order::Stats => {
                self.views.run(|connection| Some(Answer::Stats(connection.call::<GetStats>(Empty {}))));
            }
            Order::Reconnect => {
                let _ = self.retry.send(());
            }
            order => return Some(order),
        }
        None
    }

    /// Gives what was asked for just before the end a moment to reach the engine.
    pub fn finish(self) {
        self.commands.finish();
        self.adds.finish();
    }
}

fn follow(paths: &Paths, messages: &SyncSender<Message>, wake: &mpsc::Receiver<()>) {
    let mut delay = FIRST_RETRY;
    loop {
        let started = Instant::now();
        let error = match forward_events(paths, messages) {
            Ok(Ended::Unheard) => return,
            Ok(Ended::Stopped) => {
                if messages.send(Message::Stopped).is_err() || !wait_for_return(paths, wake) {
                    return;
                }
                delay = FIRST_RETRY;
                continue;
            }
            Err(error) => error,
        };
        if messages.send(Message::Lost(describe_loss(&error))).is_err() {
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

/// Returns false if this program is about to end.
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
    /// This program is about to end.
    Unheard,
    Stopped,
}

fn forward_events(paths: &Paths, messages: &SyncSender<Message>) -> Result<Ended, Error> {
    let mut client = Client::connect_or_start(paths)?;
    let engine = client.call::<Info>(Empty {})?;
    if engine.protocol != PROTOCOL_VERSION {
        return Err(Error::Protocol(format!(
            "version {} is still running and does not match. Quit, run 'ldm stop' and start again",
            engine.version
        )));
    }
    let mut events = client.subscribe()?;
    loop {
        let message = match events.wait()? {
            Notification::Shutdown => return Ok(Ended::Stopped),
            Notification::Snapshot(snapshot) => Message::Snapshot(Box::new(snapshot)),
            Notification::Event(event) => Message::Event(Box::new(event)),
        };
        // Blocks when the screen falls behind; the engine then notices and sends a new snapshot.
        if messages.send(message).is_err() {
            return Ok(Ended::Unheard);
        }
    }
}

struct Connection {
    paths: Paths,
    timeout: Option<Duration>,
    client: Option<Client>,
}

impl Connection {
    fn command(&mut self, command: Command) -> Result<(), String> {
        match command {
            Command::Pause(id) => self.call::<Pause>(Id { id }).map(drop),
            Command::Resume(id) => self.call::<Resume>(Id { id }).map(drop),
            Command::Cancel(id) => self.call::<Cancel>(Id { id }).map(drop),
            Command::Remove { id, delete_file } => {
                self.call::<RemoveDownload>(Remove { id, delete_file }).map(drop)
            }
            Command::SetPriority(id, priority) => {
                self.call::<SetPriority>(SetPriorityParams { id, priority }).map(drop)
            }
            Command::SetLimit(id, speed_limit) => {
                self.call::<SetSpeedLimit>(SpeedLimit { id, speed_limit }).map(drop)
            }
            Command::SelectFiles(id, files) => {
                self.call::<SelectFiles>(SelectFilesParams { id, files }).map(drop)
            }
            Command::PauseAll => self.call::<PauseAll>(Empty {}).map(drop),
            Command::ResumeAll => self.call::<ResumeAll>(Empty {}).map(drop),
            Command::ClearFinished => self.call::<ClearFinished>(Empty {}).map(drop),
        }
    }

    /// Errors are ready to be shown.
    fn call<M: Method>(&mut self, params: M::Params) -> Result<M::Output, String>
    where
        M::Params: Clone,
    {
        // An idle connection only turns out to be dead when it is used. The engine was started
        // again since then, so ask the new one.
        if self.client.is_some() {
            match self.call_once::<M>(params.clone()) {
                Err(error) if is_gone(&error) => {}
                result => return result.map_err(|error| describe(&error)),
            }
        }
        self.call_once::<M>(params).map_err(|error| describe(&error))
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

type Job = Box<dyn FnOnce(&mut Connection) -> Option<Answer> + Send>;

struct Worker {
    jobs: mpsc::Sender<Job>,
    finished: mpsc::Receiver<()>,
}

impl Worker {
    fn spawn(name: &str, paths: &Paths, timeout: Option<Duration>, messages: SyncSender<Message>) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (done, finished) = mpsc::channel();
        let mut connection = Connection { paths: paths.clone(), timeout, client: None };
        spawn(name, move || {
            for job in queue {
                if let Some(answer) = job(&mut connection) {
                    // At the end nobody listens, but the rest is still to be done.
                    let _ = messages.send(Message::Answer(Box::new(answer)));
                }
            }
            let _ = done.send(());
        });
        Self { jobs, finished }
    }

    fn run(&self, job: impl FnOnce(&mut Connection) -> Option<Answer> + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }

    fn finish(self) {
        drop(self.jobs);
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
        Error::Io(error) if matches!(error.kind(), WouldBlock | TimedOut) => {
            "the download engine does not answer".into()
        }
        Error::Rpc(error) => explain(error),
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
    use super::*;

    #[test]
    fn errors_read_like_sentences() {
        let refused = Error::Io(ConnectionRefused.into());
        assert_eq!(describe(&refused), "The download engine is not running");
        assert_eq!(describe(&Error::Io(WouldBlock.into())), "The download engine does not answer");
        let unknown =
            RpcError { code: error_code::METHOD_NOT_FOUND, message: "unknown method a".into(), data: None };
        assert!(describe(&Error::Rpc(unknown)).starts_with("The download engine cannot do this"));
    }

    #[test]
    fn a_lost_connection_is_announced_as_temporary() {
        assert!(describe_loss(&Error::Disconnected).starts_with("Reconnecting"));
        let broken = Error::CannotStart("ldmd: not found".into());
        assert_eq!(describe_loss(&broken), "Cannot start the download engine: ldmd: not found");
        assert!(!is_gone(&Error::Io(WouldBlock.into())));
    }
}
