use std::io;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ldm_engine::types::{AddRequest, EngineEvent, MediaSettings};
use ldm_engine::{Engine, Error};
use ldm_ipc::protocol::*;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Notify, watch};
use tokio::time::timeout;

use crate::platform::{Door, Reader, Writer};

/// Calls that take long and are of no use to anybody else.
const ASKS_OTHERS: [&str; 3] = [InspectTorrent::NAME, InspectMedia::NAME, InspectPage::NAME];
const FAREWELL_TIMEOUT: Duration = Duration::from_millis(500);

pub struct Server {
    engine: Engine,
    door: Door,
    clients: AtomicUsize,
    /// Every subscriber holds a receiver until it was told about the shutdown.
    stopping: watch::Sender<bool>,
    /// Fires once the engine has stopped on a client's request.
    pub shut_down: Notify,
}

impl Server {
    pub fn new(engine: Engine, door: Door) -> Self {
        Self {
            engine,
            door,
            clients: AtomicUsize::new(0),
            stopping: watch::Sender::new(false),
            shut_down: Notify::new(),
        }
    }

    pub fn has_clients(&self) -> bool {
        self.clients.load(Ordering::Relaxed) > 0
    }

    pub fn is_stopping(&self) -> bool {
        *self.stopping.borrow()
    }

    pub async fn stop_engine(&self) {
        self.stopping.send_replace(true);
        // New clients shall start a new engine instead of waiting for this one.
        self.door.close();
        self.engine.shutdown().await;
        // A subscriber that does not read must not keep the engine alive.
        let _ = timeout(FAREWELL_TIMEOUT, self.stopping.closed()).await;
    }

    pub fn serve(self: Arc<Self>, connection: (Reader, Writer)) {
        self.clients.fetch_add(1, Ordering::Relaxed);
        tokio::spawn(async move {
            // Clients come and go; a broken connection is not worth a message.
            let _ = Connection::new(&self, connection).run().await;
            self.clients.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

struct Connection<'a> {
    server: &'a Server,
    reader: BufReader<Reader>,
    writer: Writer,
    /// Incomplete line. Lives here because reading is cancelled by events.
    line: Vec<u8>,
    events: Option<Receiver<EngineEvent>>,
    stopping: Option<watch::Receiver<bool>>,
}

enum Input {
    Line,
    TooLong,
    Closed,
}

impl<'a> Connection<'a> {
    fn new(server: &'a Server, (reader, writer): (Reader, Writer)) -> Self {
        Self {
            server,
            reader: BufReader::new(reader),
            writer,
            line: Vec::new(),
            events: None,
            stopping: None,
        }
    }

    async fn run(mut self) -> io::Result<()> {
        loop {
            tokio::select! {
                input = read_line(&mut self.reader, &mut self.line) => match input? {
                    Input::Line => {
                        let line = std::mem::take(&mut self.line);
                        if !line.trim_ascii().is_empty() {
                            self.handle(&line).await?;
                        }
                    }
                    Input::TooLong => {
                        let error = rpc_error(error_code::INVALID_REQUEST, "the message is too long");
                        return self.respond(Value::Null, Err(error)).await;
                    }
                    Input::Closed => return Ok(()),
                },
                event = next_event(&mut self.events) => match event {
                    Ok(event) => self.notify(NOTIFY_EVENT, json!(event)).await?,
                    Err(RecvError::Lagged(_)) => self.send_snapshot().await?,
                    Err(RecvError::Closed) => return Ok(()),
                },
                () = stopping(&mut self.stopping) => {
                    self.notify(NOTIFY_SHUTDOWN, Value::Null).await?;
                    self.stopping = None;
                }
            }
        }
    }

    async fn handle(&mut self, line: &[u8]) -> io::Result<()> {
        let value: Value = match serde_json::from_slice(line) {
            Ok(value) => value,
            Err(_) => {
                return self.respond(Value::Null, Err(rpc_error(error_code::PARSE, "invalid JSON"))).await;
            }
        };
        let id = value.get("id").cloned();
        let request: Request = match serde_json::from_value(value) {
            Ok(request) => request,
            Err(_) => {
                let error = rpc_error(error_code::INVALID_REQUEST, "not a JSON-RPC request");
                return self.respond(id.unwrap_or_default(), Err(error)).await;
            }
        };
        let subscribes = request.method == Subscribe::NAME;
        let stops = request.method == Shutdown::NAME;
        if request.method == Add::NAME && request.params["verify"] == true {
            return self.add_verified(id.unwrap_or_default(), request).await;
        }
        let result = if ASKS_OTHERS.contains(&request.method.as_str()) {
            tokio::select! {
                result = dispatch(self.server, request) => result,
                // Nobody waits for the answer any more, and looking for it costs others something.
                () = hung_up(&mut self.reader) => return Err(io::ErrorKind::ConnectionAborted.into()),
            }
        } else {
            dispatch(self.server, request).await
        };
        let succeeded = result.is_ok();
        let answered = match id {
            Some(id) => self.respond(id, result).await,
            None => Ok(()),
        };
        if stops {
            // Even if nobody is left to hear the answer: the engine has ended.
            self.server.shut_down.notify_one();
        }
        answered?;
        if subscribes && succeeded {
            self.stopping = Some(self.server.stopping.subscribe());
            self.send_snapshot().await?;
        }
        Ok(())
    }

    /// The browser goes on with its own copy unless it hears that the engine
    /// has accepted, so a download it did not hear about must not stay.
    async fn add_verified(&mut self, id: Value, request: Request) -> io::Result<()> {
        let params = with_defaults(request.params, &self.server.engine.settings().media);
        let request = match parse::<Add>(params) {
            Ok(request) => request,
            Err(error) => return self.respond(id, Err(error)).await,
        };
        let mut adding = pin!(self.server.engine.add_or_find(request));
        let (result, gone) = tokio::select! {
            result = &mut adding => (result, false),
            // Interrupting it could leave the download behind.
            () = hung_up(&mut self.reader) => (adding.await, true),
        };
        // A torrent that was in the list before is none of this client's business.
        let added = result.as_ref().ok().filter(|(_, is_new)| *is_new).map(|(download, _)| download.id);
        let result = answer::<Add>(result.map(|(download, _)| download));
        let answered = match gone {
            true => Err(io::ErrorKind::ConnectionAborted.into()),
            false => self.respond(id, result).await,
        };
        if let (Err(_), Some(added)) = (&answered, added) {
            let _ = self.server.engine.remove(added, true).await;
        }
        answered
    }

    async fn send_snapshot(&mut self) -> io::Result<()> {
        let (snapshot, events) = self.server.engine.subscribe();
        self.events = Some(events);
        self.notify(NOTIFY_SNAPSHOT, json!(snapshot)).await
    }

    async fn notify(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.write(&json!({ "jsonrpc": "2.0", "method": method, "params": params })).await
    }

    async fn respond(&mut self, id: Value, result: Result<Value, RpcError>) -> io::Result<()> {
        let (result, error) = match result {
            Ok(result) => (Some(result), None),
            Err(error) => (None, Some(error)),
        };
        self.write(&json!(Response { jsonrpc: "2.0".into(), id, result, error })).await
    }

    async fn write(&mut self, message: &Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.writer.write_all(&line).await
    }
}

async fn dispatch(server: &Server, request: Request) -> Result<Value, RpcError> {
    let engine = &server.engine;
    let params = request.params;
    match request.method.as_str() {
        Info::NAME => answer::<Info>(Ok(EngineInfo {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
            pid: std::process::id(),
        })),
        Shutdown::NAME => {
            server.stop_engine().await;
            answer::<Shutdown>(Ok(Empty {}))
        }
        Add::NAME => {
            let params = with_defaults(params, &engine.settings().media);
            answer::<Add>(engine.add(parse::<Add>(params)?).await)
        }
        List::NAME => answer::<List>(Ok(engine.list())),
        Get::NAME => answer::<Get>(engine.get(parse::<Get>(params)?.id)),
        Pause::NAME => answer::<Pause>(engine.pause(parse::<Pause>(params)?.id).await),
        Resume::NAME => answer::<Resume>(engine.resume(parse::<Resume>(params)?.id).await),
        Cancel::NAME => answer::<Cancel>(engine.cancel(parse::<Cancel>(params)?.id).await),
        RemoveDownload::NAME => {
            let Remove { id, delete_file } = parse::<RemoveDownload>(params)?;
            answer::<RemoveDownload>(engine.remove(id, delete_file).await.map(|()| Empty {}))
        }
        SetSpeedLimit::NAME => {
            let SpeedLimit { id, speed_limit } = parse::<SetSpeedLimit>(params)?;
            answer::<SetSpeedLimit>(engine.set_speed_limit(id, speed_limit).await)
        }
        SetPriority::NAME => {
            let SetPriorityParams { id, priority } = parse::<SetPriority>(params)?;
            answer::<SetPriority>(engine.set_priority(id, priority).await)
        }
        Details::NAME => answer::<Details>(engine.details(parse::<Details>(params)?.id)),
        SelectFiles::NAME => {
            let SelectFilesParams { id, files } = parse::<SelectFiles>(params)?;
            answer::<SelectFiles>(engine.select_files(id, files).await)
        }
        InspectTorrent::NAME => {
            let InspectParams { url, torrent } = parse::<InspectTorrent>(params)?;
            answer::<InspectTorrent>(engine.inspect_torrent(url, torrent).await)
        }
        SetWhenDone::NAME => {
            answer::<SetWhenDone>(Ok(engine.set_when_done(parse::<SetWhenDone>(params)?.action)))
        }
        MoveInQueue::NAME => {
            let MoveParams { id, to } = parse::<MoveInQueue>(params)?;
            answer::<MoveInQueue>(engine.move_in_queue(id, to).await)
        }
        SetStartAt::NAME => {
            let StartAtParams { id, start_at } = parse::<SetStartAt>(params)?;
            answer::<SetStartAt>(engine.set_start_at(id, start_at).await)
        }
        Relocate::NAME => {
            let RelocateParams { id, filename, directory } = parse::<Relocate>(params)?;
            answer::<Relocate>(engine.relocate(id, filename, directory).await)
        }
        Renew::NAME => {
            let RenewParams { id, url, headers, cookies, referrer, user_agent } = parse::<Renew>(params)?;
            let request = AddRequest { headers, cookies, referrer, user_agent, ..AddRequest::new(url) };
            answer::<Renew>(engine.renew(id, request).await)
        }
        AwaitLink::NAME => {
            let AwaitLinkParams { id, awaits } = parse::<AwaitLink>(params)?;
            answer::<AwaitLink>(engine.await_link(id, awaits).await)
        }
        Unpack::NAME => answer::<Unpack>(engine.unpack(parse::<Unpack>(params)?.id).await),
        ReadLinks::NAME => answer::<ReadLinks>(Ok(engine.read_links(&parse::<ReadLinks>(params)?.text))),
        InspectPage::NAME => {
            let PageParams { url, cookies } = parse::<InspectPage>(params)?;
            answer::<InspectPage>(engine.page_links(&url, cookies).await)
        }
        InspectMedia::NAME => {
            let PageParams { url, cookies } = parse::<InspectMedia>(params)?;
            answer::<InspectMedia>(engine.inspect_media(&url, cookies).await)
        }
        GetMediaTools::NAME => answer::<GetMediaTools>(Ok(engine.media_tools().await)),
        InstallMediaTools::NAME => answer::<InstallMediaTools>(engine.install_media_tools().await),
        RemoveMediaTools::NAME => answer::<RemoveMediaTools>(engine.remove_media_tools().await),
        ListLogins::NAME => answer::<ListLogins>(Ok(engine.logins())),
        SetLogin::NAME => {
            let LoginParams { host, username, password } = parse::<SetLogin>(params)?;
            answer::<SetLogin>(engine.set_login(&host, username, password).await)
        }
        RemoveLogin::NAME => {
            answer::<RemoveLogin>(engine.remove_login(&parse::<RemoveLogin>(params)?.host).await)
        }
        GetStats::NAME => answer::<GetStats>(Ok(engine.stats().await)),
        PauseAll::NAME => answer::<PauseAll>(engine.pause_all().await.map(|()| Empty {})),
        ResumeAll::NAME => answer::<ResumeAll>(engine.resume_all().await.map(|()| Empty {})),
        ClearFinished::NAME => answer::<ClearFinished>(engine.clear_finished().await.map(|()| Empty {})),
        GetSettings::NAME => answer::<GetSettings>(Ok(engine.settings())),
        UpdateSettings::NAME => {
            answer::<UpdateSettings>(engine.update_settings(parse::<UpdateSettings>(params)?).await)
        }
        Subscribe::NAME => answer::<Subscribe>(Ok(Empty {})),
        method => Err(rpc_error(error_code::METHOD_NOT_FOUND, format!("unknown method {method}"))),
    }
}

/// Appends to `line` until it is complete. Safe to cancel and call again.
async fn read_line(reader: &mut BufReader<Reader>, line: &mut Vec<u8>) -> io::Result<Input> {
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(Input::Closed);
        }
        let end = available.iter().position(|&byte| byte == b'\n');
        let used = end.map_or(available.len(), |end| end + 1);
        line.extend_from_slice(&available[..used]);
        reader.consume(used);
        if line.len() > MAX_MESSAGE_BYTES {
            return Ok(Input::TooLong);
        }
        if end.is_some() {
            return Ok(Input::Line);
        }
    }
}

/// Resolves when the client has closed the connection, not when it sends more.
async fn hung_up(reader: &mut BufReader<Reader>) {
    if matches!(reader.fill_buf().await, Ok(available) if !available.is_empty()) {
        std::future::pending::<()>().await;
    }
}

async fn next_event(events: &mut Option<Receiver<EngineEvent>>) -> Result<EngineEvent, RecvError> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

async fn stopping(stopping: &mut Option<watch::Receiver<bool>>) {
    match stopping {
        Some(stopping) => {
            let _ = stopping.wait_for(|stopping| *stopping).await;
        }
        None => std::future::pending().await,
    }
}

/// A request for a video says only what differs from the settings. Later, nobody could tell "the best" from
/// nothing at all.
fn with_defaults(mut params: Value, settings: &MediaSettings) -> Value {
    if let Some(media) = params.get_mut("media").and_then(Value::as_object_mut) {
        let defaults = [
            ("format", json!(settings.format)),
            ("max_height", json!(settings.max_height)),
            ("subtitles", json!(settings.subtitles)),
        ];
        for (name, value) in defaults {
            media.entry(name).or_insert(value);
        }
    }
    params
}

fn parse<M: Method>(params: Value) -> Result<M::Params, RpcError> {
    // The details could quote a cookie, so they stay out of the message.
    serde_json::from_value(params)
        .map_err(|_| rpc_error(error_code::INVALID_PARAMS, format!("invalid parameters for {}", M::NAME)))
}

fn answer<M: Method>(result: Result<M::Output, Error>) -> Result<Value, RpcError> {
    match result {
        Ok(output) => {
            serde_json::to_value(output).map_err(|error| rpc_error(error_code::INTERNAL, error.to_string()))
        }
        Err(error) => {
            let code = match &error {
                Error::NotFound(_) => error_code::NOT_FOUND,
                Error::Invalid(_) => error_code::INVALID,
                Error::Rejected(_) => error_code::REJECTED,
                Error::WrongState(_) => error_code::WRONG_STATE,
                Error::Known(_) => error_code::KNOWN,
                Error::NeedsTools => error_code::NEEDS_TOOLS,
                Error::NoMedia(_) => error_code::NO_MEDIA,
                Error::NeedsLogin(_) => error_code::NEEDS_LOGIN,
                Error::Io(_) => error_code::INTERNAL,
            };
            let data = match error {
                Error::Known(id) => Some(ErrorData { id }),
                _ => None,
            };
            Err(RpcError { data, ..rpc_error(code, error.to_string()) })
        }
    }
}

fn rpc_error(code: i64, message: impl Into<String>) -> RpcError {
    RpcError { code, message: message.into(), data: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_as_the_settings_say() {
        let settings =
            MediaSettings { max_height: Some(720), subtitles: vec!["de".into()], ..Default::default() };
        let media =
            |media: Value| with_defaults(json!({ "url": "u", "media": media }), &settings)["media"].clone();
        assert_eq!(media(json!({})), json!({ "format": "best", "max_height": 720, "subtitles": ["de"] }));
        assert_eq!(
            media(json!({ "format": "mp3", "max_height": null, "subtitles": [] })),
            json!({ "format": "mp3", "max_height": null, "subtitles": [] })
        );
        assert_eq!(with_defaults(json!({ "url": "u" }), &settings), json!({ "url": "u" }));
        assert_eq!(media(Value::Null), Value::Null);
    }
}
