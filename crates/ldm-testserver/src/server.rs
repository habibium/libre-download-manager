use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rustix::net::{RecvFlags, Shutdown, recv, sockopt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::runtime::Runtime;
use tokio::sync::watch;

use crate::content::{Content, mix};
use crate::http::{Request, gzip, parse_range, reason};
use crate::resource::{Body, Framing, Overload, Ranges, Resource};

const MAX_HEAD: usize = 64 * 1024;
const MAX_REQUEST_BODY: usize = 1024 * 1024;
/// Small, so that "bytes sent" stays close to what the client has received.
const SEND_BUFFER: u32 = 256 * 1024;

/// How far a limited sender may get behind and catch up again.
const BURST: Duration = Duration::from_millis(100);

/// Runs on threads of its own, so that neither side slows the other down.
/// Everything stops when this is dropped.
pub struct TestServer {
    shared: Arc<Shared>,
    address: SocketAddr,
    runtime: Option<Runtime>,
}

/// A mounted resource. Changes apply to the next request, only `throttle` also
/// to running responses.
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Shared>,
    mount: Arc<Mount>,
    address: SocketAddr,
}

/// A recorded request.
#[derive(Debug, Clone)]
pub struct Hit {
    pub request: Request,
    /// Counts from 1 over the lifetime of the server.
    pub connection: u64,
    /// `0` until the response has started, or if there never was one.
    pub status: u16,
    /// Position of the first body byte in the file.
    pub offset: u64,
    /// Body bytes handed to the kernel, without framing.
    pub sent: u64,
    pub started: Instant,
    pub ended: Option<Instant>,
}

impl Hit {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.request.header(name)
    }

    pub fn range(&self) -> Option<(u64, Option<u64>)> {
        self.request.range()
    }
}

impl TestServer {
    /// On a free port of 127.0.0.1.
    pub async fn start() -> Self {
        Self::start_blocking()
    }

    pub fn start_blocking() -> Self {
        Self::bind((Ipv4Addr::LOCALHOST, 0).into()).expect("cannot start the test server")
    }

    pub fn bind(address: SocketAddr) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
        let listen = || {
            let _context = runtime.enter();
            let socket = if address.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
            socket.set_reuseaddr(true)?;
            socket.set_send_buffer_size(SEND_BUFFER)?;
            socket.bind(address)?;
            let listener = socket.listen(1024)?;
            Ok((listener.local_addr()?, listener))
        };
        let (address, listener) = match listen() {
            Ok(found) => found,
            Err(error) => {
                // Just dropping it panics in a test that is asynchronous.
                runtime.shutdown_background();
                return Err(error);
            }
        };
        let shared = Arc::new(Shared::default());
        runtime.spawn(accept(listener, shared.clone()));
        Ok(Self { shared, address, runtime: Some(runtime) })
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    /// The same server under another host name, which makes it another origin.
    pub fn url_on(&self, host: &str, path: &str) -> String {
        format!("http://{host}:{}{path}", self.port())
    }

    /// Replaces whatever was there. `path` must match the request byte by byte.
    pub fn mount(&self, path: &str, resource: Resource) -> Handle {
        assert!(path.starts_with('/'), "{path} is not a path");
        let mount = Arc::new(Mount {
            path: path.into(),
            resource: Mutex::new(resource),
            responses: Mutex::default(),
            sent: AtomicU64::new(0),
            due: Mutex::new(Instant::now()),
            cut: watch::Sender::new(0),
        });
        lock(&self.shared.mounts).insert(path.into(), mount.clone());
        Handle { shared: self.shared.clone(), mount, address: self.address }
    }

    /// A well-behaved file with content derived from its path.
    pub fn file(&self, path: &str, size: u64) -> Handle {
        self.mount(path, Resource::new(content_for(path, size)))
    }

    pub fn hits(&self) -> Vec<Hit> {
        self.shared.hits(|_| true)
    }

    /// TCP connections accepted so far.
    pub fn connections(&self) -> u64 {
        self.shared.connections.load(Ordering::SeqCst)
    }

    /// Ends all connections and closes new ones without an answer.
    pub fn set_offline(&self, offline: bool) {
        self.shared.offline.store(offline, Ordering::SeqCst);
        if offline {
            self.cut_connections();
        }
    }

    /// Resets every open connection.
    pub fn cut_connections(&self) {
        self.shared.cut.send_modify(|count| *count += 1);
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// What [`TestServer::file`] serves.
pub fn content_for(path: &str, size: u64) -> Content {
    Content::new(path.bytes().fold(0, |seed, byte| mix(seed ^ u64::from(byte))), size)
}

impl Handle {
    pub fn url(&self) -> String {
        format!("http://{}{}", self.address, self.mount.path)
    }

    pub fn url_on(&self, host: &str) -> String {
        format!("http://{host}:{}{}", self.address.port(), self.mount.path)
    }

    pub fn resource(&self) -> Resource {
        lock(&self.mount.resource).clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut Resource)) {
        change(&mut lock(&self.mount.resource));
    }

    /// Panics for resources with a fixed body.
    pub fn content(&self) -> Content {
        match self.resource().body {
            Body::Generated(content) => content,
            Body::Bytes(_) => panic!("{} has a fixed body", self.mount.path),
        }
    }

    /// The file changes on the server, together with whichever validators it
    /// has. Running responses go on with the old content, as after a rename.
    pub fn replace(&self, content: Content) {
        self.update(|resource| {
            resource.body = Body::Generated(content);
            if let Some(modified) = &mut resource.last_modified {
                *modified += 3600;
            }
        });
    }

    /// Resets the connections that are being served from this resource.
    pub fn cut_connections(&self) {
        self.mount.cut.send_modify(|count| *count += 1);
    }

    /// Closes some of the connections that are being served from this resource.
    pub fn close_connections(&self, count: usize) {
        for response in lock(&self.mount.responses).open.iter().take(count) {
            let _ = rustix::net::shutdown(&response.stream, Shutdown::Both);
        }
    }

    pub fn hits(&self) -> Vec<Hit> {
        self.shared.hits(|path| path == self.mount.path)
    }

    /// Body bytes over all responses.
    pub fn sent(&self) -> u64 {
        self.mount.sent.load(Ordering::SeqCst)
    }

    /// Requests being answered right now, each on a connection of its own.
    pub fn active(&self) -> usize {
        let mut responses = lock(&self.mount.responses);
        responses.settle();
        responses.open.len()
    }

    pub fn peak_connections(&self) -> usize {
        lock(&self.mount.responses).peak
    }
}

#[derive(Default)]
struct Shared {
    mounts: Mutex<HashMap<String, Arc<Mount>>>,
    records: Mutex<Vec<Arc<Record>>>,
    connections: AtomicU64,
    offline: AtomicBool,
    cut: watch::Sender<u64>,
}

impl Shared {
    fn hits(&self, wanted: impl Fn(&str) -> bool) -> Vec<Hit> {
        lock(&self.records)
            .iter()
            .filter(|record| wanted(&record.request.path))
            .map(|r| r.snapshot())
            .collect()
    }
}

struct Mount {
    path: String,
    resource: Mutex<Resource>,
    responses: Mutex<Responses>,
    sent: AtomicU64,
    /// When the next byte may go out, with a limited `bandwidth`.
    due: Mutex<Instant>,
    cut: watch::Sender<u64>,
}

impl Mount {
    fn reserve(&self, bytes: u64, bandwidth: u64) -> Instant {
        let mut due = lock(&self.due);
        *due = (*due).max(Instant::now() - BURST) + Duration::from_secs_f64(bytes as f64 / bandwidth as f64);
        *due
    }
}

#[derive(Default)]
struct Responses {
    open: Vec<OpenResponse>,
    peak: usize,
    next: u64,
}

struct OpenResponse {
    id: u64,
    stream: Arc<TcpStream>,
    admitted: bool,
}

impl Responses {
    /// Forgets connections that the client has closed but whose task has not
    /// noticed yet; they would make the peak too high.
    fn settle(&mut self) {
        self.open.retain(|response| !peer_has_closed(&response.stream));
    }
}

struct Entered {
    mount: Arc<Mount>,
    id: u64,
    admitted: bool,
}

impl Entered {
    fn new(mount: &Arc<Mount>, stream: &Arc<TcpStream>, limit: Option<u32>) -> Self {
        let mut responses = lock(&mount.responses);
        responses.settle();
        let served = responses.open.iter().filter(|response| response.admitted).count();
        let admitted = limit.is_none_or(|limit| served < limit as usize);
        let id = responses.next;
        responses.next += 1;
        responses.open.push(OpenResponse { id, stream: stream.clone(), admitted });
        responses.peak = responses.peak.max(responses.open.len());
        Self { mount: mount.clone(), id, admitted }
    }
}

impl Drop for Entered {
    fn drop(&mut self) {
        lock(&self.mount.responses).open.retain(|response| response.id != self.id);
    }
}

struct Record {
    request: Request,
    connection: u64,
    status: AtomicU16,
    offset: AtomicU64,
    sent: AtomicU64,
    started: Instant,
    ended: Mutex<Option<Instant>>,
}

impl Record {
    fn snapshot(&self) -> Hit {
        Hit {
            request: self.request.clone(),
            connection: self.connection,
            status: self.status.load(Ordering::SeqCst),
            offset: self.offset.load(Ordering::SeqCst),
            sent: self.sent.load(Ordering::SeqCst),
            started: self.started,
            ended: *lock(&self.ended),
        }
    }
}

struct Connection {
    stream: Arc<TcpStream>,
    id: u64,
    inbox: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    KeepAlive,
    Close,
    Reset,
}

async fn accept(listener: TcpListener, shared: Arc<Shared>) {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            // Usually out of file descriptors.
            tokio::time::sleep(Duration::from_millis(10)).await;
            continue;
        };
        let id = shared.connections.fetch_add(1, Ordering::SeqCst) + 1;
        if shared.offline.load(Ordering::SeqCst) {
            continue;
        }
        let _ = stream.set_nodelay(true);
        let shared = shared.clone();
        tokio::spawn(async move {
            let mut cut = shared.cut.subscribe();
            let mut connection = Connection { stream: Arc::new(stream), id, inbox: Vec::new() };
            let stream = connection.stream.clone();
            tokio::select! {
                _ = connection.serve(&shared) => {}
                _ = cut.changed() => reset(&stream),
            }
        });
    }
}

impl Connection {
    async fn serve(&mut self, shared: &Shared) -> io::Result<()> {
        while let Some(request) = self.read_request().await? {
            match self.respond(shared, request).await? {
                After::KeepAlive => {}
                After::Close => break,
                After::Reset => {
                    reset(&self.stream);
                    break;
                }
            }
        }
        Ok(())
    }

    /// `false` at the end of the stream.
    async fn receive(&mut self) -> io::Result<bool> {
        let mut buffer = [0; 8 * 1024];
        loop {
            self.stream.readable().await?;
            match self.stream.try_read(&mut buffer) {
                Ok(0) => return Ok(false),
                Ok(read) => {
                    self.inbox.extend_from_slice(&buffer[..read]);
                    return Ok(true);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
        }
    }

    async fn peer_closed(&mut self) {
        while let Ok(true) = self.receive().await {}
    }

    async fn read_request(&mut self) -> io::Result<Option<Request>> {
        let head_end = loop {
            if let Some(position) = self.inbox.windows(4).position(|window| window == b"\r\n\r\n") {
                break position;
            }
            if self.inbox.len() > MAX_HEAD {
                self.write(b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\n\r\n")
                    .await?;
                return Ok(None);
            }
            if !self.receive().await? {
                return Ok(None);
            }
        };
        let head = String::from_utf8_lossy(&self.inbox[..head_end]).into_owned();
        self.inbox.drain(..head_end + 4);
        let Some(mut request) = Request::parse(&head) else {
            self.write(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n").await?;
            return Ok(None);
        };
        let length = request.header("content-length").and_then(|value| value.parse().ok()).unwrap_or(0);
        if length > MAX_REQUEST_BODY {
            return Ok(None);
        }
        while self.inbox.len() < length {
            if !self.receive().await? {
                return Ok(None);
            }
        }
        request.body = self.inbox.drain(..length).collect();
        Ok(Some(request))
    }

    async fn write(&self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            data = &data[self.write_some(data).await?..];
        }
        Ok(())
    }

    async fn write_some(&self, data: &[u8]) -> io::Result<usize> {
        loop {
            self.stream.writable().await?;
            match self.stream.try_write(data) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                result => return result,
            }
        }
    }

    async fn respond(&mut self, shared: &Shared, request: Request) -> io::Result<After> {
        let record = Arc::new(Record {
            request: request.clone(),
            connection: self.id,
            status: AtomicU16::new(0),
            offset: AtomicU64::new(0),
            sent: AtomicU64::new(0),
            started: Instant::now(),
            ended: Mutex::new(None),
        });
        lock(&shared.records).push(record.clone());
        let mount = lock(&shared.mounts).get(&request.path).cloned();
        let result = match mount {
            Some(mount) => {
                let mut cut = mount.cut.subscribe();
                tokio::select! {
                    result = self.respond_from(&mount, &request, &record) => result,
                    _ = cut.changed() => Ok(After::Reset),
                }
            }
            None => self.respond_with_status(&request, &record, 404, &[]).await,
        };
        *lock(&record.ended) = Some(Instant::now());
        result
    }

    async fn respond_with_status(
        &mut self,
        request: &Request,
        record: &Record,
        status: u16,
        headers: &[(&str, String)],
    ) -> io::Result<After> {
        let text = format!("{status} {}\n", reason(status));
        let close = request.wants_close();
        let mut head = Head::new(status, close);
        head.add("Content-Type", "text/plain");
        head.add("Content-Length", text.len());
        for (name, value) in headers {
            head.add(name, value);
        }
        record.status.store(status, Ordering::SeqCst);
        let mut response = head.finish();
        if request.method != "HEAD" {
            response.extend_from_slice(text.as_bytes());
        }
        self.write(&response).await?;
        Ok(if close { After::Close } else { After::KeepAlive })
    }

    async fn respond_from(
        &mut self,
        mount: &Arc<Mount>,
        request: &Request,
        record: &Record,
    ) -> io::Result<After> {
        let mut plan = lock(&mount.resource).clone();
        let live_throttle = plan.throttle;
        if let Some(hook) = plan.hook.clone() {
            hook(request, &mut plan);
        }
        let throttle = (plan.throttle != live_throttle).then_some(plan.throttle);

        let entered = Entered::new(mount, &self.stream, plan.max_connections);
        if !plan.delay.is_zero() {
            tokio::select! {
                _ = tokio::time::sleep(plan.delay) => {}
                _ = self.peer_closed() => return Ok(After::Close),
            }
        }
        if plan.hang_up.as_ref().is_some_and(|times| times.take()) {
            return Ok(After::Close);
        }
        if !entered.admitted {
            return match plan.overload {
                Overload::Unavailable => self.respond_with_status(request, record, 503, &[]).await,
                Overload::Close => Ok(After::Close),
            };
        }
        if let Some(failure) = &plan.failure
            && failure.times.take()
        {
            let retry_after = failure.retry_after.map(|seconds| ("Retry-After", seconds.to_string()));
            return self.respond_with_status(request, record, failure.status, retry_after.as_slice()).await;
        }
        if plan.method.is_some_and(|method| method != request.method) {
            return self.respond_with_status(request, record, 405, &[]).await;
        }
        if let Some((left, status)) = &plan.expiry
            && !left.take()
        {
            return self.respond_with_status(request, record, *status, &[]).await;
        }
        if let Some(login) = &plan.login
            && !request.header("authorization").is_some_and(|answer| login.admits(answer, &request.method))
        {
            let challenge = [("WWW-Authenticate", login.challenge())];
            return self.respond_with_status(request, record, 401, &challenge).await;
        }
        if !plan.admits(request) {
            return self.respond_with_status(request, record, 403, &[]).await;
        }
        if let Some((status, location)) = &plan.redirect {
            let mut headers = vec![("Location", location.clone())];
            headers.extend(plan.headers.iter().map(|(name, value)| (name.as_str(), value.clone())));
            return self.respond_with_status(request, record, *status, &headers).await;
        }
        if let Some(status) = failed_precondition(&plan, request) {
            return self.respond_with_status(request, record, status, &[]).await;
        }
        self.send_file(mount, request, record, &plan, throttle).await
    }

    async fn send_file(
        &mut self,
        mount: &Mount,
        request: &Request,
        record: &Record,
        plan: &Resource,
        throttle: Option<u64>,
    ) -> io::Result<After> {
        let compressed = (plan.gzip && request.accepts_gzip()).then(|| {
            let mut plain = Vec::new();
            while (plain.len() as u64) < plan.body.len() {
                plain.extend_from_slice(plan.body.slice(plain.len() as u64));
            }
            Body::Bytes(gzip(&plain).into())
        });
        let body = compressed.as_ref().unwrap_or(&plan.body);
        let size = body.len();

        let requested = match plan.ranges {
            Ranges::No | Ranges::Ignored => None,
            _ if compressed.is_some() || !if_range_matches(plan, request) => None,
            _ => request.header("range").and_then(parse_range),
        };
        let range = match requested.map(|spec| spec.resolve(size)) {
            Some(None) if size > 0 || plan.empty_is_416 => {
                let content_range = [("Content-Range", format!("bytes */{size}"))];
                return self.respond_with_status(request, record, 416, &content_range).await;
            }
            Some(range) => range,
            None => None,
        };
        let (start, end) = match (range, plan.ranges) {
            (None, _) => (0, size),
            (Some((start, end)), Ranges::Shifted(by)) => {
                let by = by.min(start);
                (start - by, end - by)
            }
            (Some((start, end)), Ranges::Capped(most)) => (start, end.min(start + most)),
            (Some(range), _) => range,
        };

        let mut framing = plan.framing;
        if framing == Framing::Chunked && request.http10 {
            framing = Framing::UntilClose;
        }
        let close = framing == Framing::UntilClose || request.wants_close();
        let status = if range.is_some() { 206 } else { 200 };
        let mut head = Head::new(status, close);
        head.add("Content-Type", &plan.content_type);
        head.add("Accept-Ranges", if plan.ranges == Ranges::No { "none" } else { "bytes" });
        match framing {
            Framing::Length => head.add("Content-Length", end - start),
            Framing::Chunked => head.add("Transfer-Encoding", "chunked"),
            Framing::UntilClose => {}
        }
        if range.is_some() && plan.ranges != Ranges::Unlabelled {
            let total = match plan.ranges {
                Ranges::WrongTotal(total) => total.to_string(),
                Ranges::UnknownTotal => "*".to_owned(),
                _ => size.to_string(),
            };
            head.add("Content-Range", format_args!("bytes {start}-{}/{total}", end - 1));
        }
        if compressed.is_some() {
            head.add("Content-Encoding", "gzip");
        }
        if plan.gzip {
            head.add("Vary", "Accept-Encoding");
        }
        if let Some(etag) = plan.etag_value() {
            head.add("ETag", etag);
        }
        if let Some(modified) = plan.last_modified_value() {
            head.add("Last-Modified", modified);
        }
        if let Some(disposition) = &plan.content_disposition {
            head.add_raw("Content-Disposition", disposition);
        }
        for (name, value) in &plan.headers {
            head.add(name, value);
        }
        record.status.store(status, Ordering::SeqCst);
        record.offset.store(start, Ordering::SeqCst);
        self.write(&head.finish()).await?;
        if request.method == "HEAD" {
            return Ok(if close { After::Close } else { After::KeepAlive });
        }

        let mut position = start;
        let mut due = Instant::now();
        while position < end {
            let done = position - start;
            if let Some(stall) = &plan.stall_after
                && done >= stall.after
                && stall.times.take()
            {
                self.peer_closed().await;
                return Ok(After::Close);
            }
            if let Some(drop) = &plan.drop_after
                && done >= drop.after
                && drop.times.take()
            {
                return Ok(if plan.drop_with_reset { After::Reset } else { After::Close });
            }

            let (live_throttle, bandwidth) = {
                let resource = lock(&mount.resource);
                (resource.throttle, resource.bandwidth)
            };
            let rate = throttle.unwrap_or(live_throttle);
            let mut length = (end - position).min(body.slice(position).len() as u64);
            for fault in [&plan.stall_after, &plan.drop_after].into_iter().flatten() {
                if fault.after > done {
                    length = length.min(fault.after - done);
                }
            }
            for limit in [rate, bandwidth].into_iter().filter(|&limit| limit > 0) {
                length = length.min((limit / 50).max(1));
            }
            let damaged = plan.damage.clone().filter(|damage| !damage.is_empty());
            if let Some(damage) = &damaged {
                let boundary = [damage.start, damage.end].into_iter().find(|&edge| edge > position);
                length = length.min(boundary.map_or(u64::MAX, |edge| edge - position));
            }
            if framing == Framing::Chunked {
                // Odd sizes and an extension, both legal, to exercise the client's parser.
                length = length.min(1 + mix(position) % 50_000);
                let extension = if done == 0 { ";name=value" } else { "" };
                self.write(format!("{length:x}{extension}\r\n").as_bytes()).await?;
            }
            let mut piece = &body.slice(position)[..length as usize];
            let wrong: Vec<u8>;
            if damaged.is_some_and(|damage| damage.contains(&position)) {
                wrong = piece.iter().map(|byte| !byte).collect();
                piece = &wrong;
            }
            while !piece.is_empty() {
                let written = self.write_some(piece).await?;
                record.sent.fetch_add(written as u64, Ordering::SeqCst);
                mount.sent.fetch_add(written as u64, Ordering::SeqCst);
                piece = &piece[written..];
            }
            if framing == Framing::Chunked {
                self.write(b"\r\n").await?;
            }
            position += length;

            if rate > 0 || bandwidth > 0 {
                if rate > 0 {
                    let earliest = Instant::now() - BURST;
                    due = due.max(earliest) + Duration::from_secs_f64(length as f64 / rate as f64);
                }
                if bandwidth > 0 {
                    due = due.max(mount.reserve(length, bandwidth));
                }
                tokio::select! {
                    _ = tokio::time::sleep_until(due.into()) => {}
                    _ = self.peer_closed() => return Ok(After::Close),
                }
            } else {
                tokio::task::consume_budget().await;
            }
        }
        if framing == Framing::Chunked {
            self.write(b"0\r\n\r\n").await?;
        }
        Ok(if close { After::Close } else { After::KeepAlive })
    }
}

/// RFC 9110, 13.1.5: only a strong match may lead to a partial response.
fn if_range_matches(plan: &Resource, request: &Request) -> bool {
    let Some(condition) = request.header("if-range") else { return true };
    if condition.starts_with("W/") || condition.starts_with('"') {
        !condition.starts_with("W/") && plan.etag_value().as_deref() == Some(condition)
    } else {
        plan.last_modified_value().as_deref() == Some(condition)
    }
}

fn failed_precondition(plan: &Resource, request: &Request) -> Option<u16> {
    let etag = plan.etag_value();
    let listed = |header: &str, strong: bool| {
        let value = request.header(header)?;
        let bare = |tag: &str| tag.trim().trim_start_matches("W/").to_owned();
        Some(
            value.trim() == "*" && etag.is_some()
                || value.split(',').any(|candidate| match &etag {
                    Some(etag) if strong => !etag.starts_with("W/") && candidate.trim() == etag,
                    Some(etag) => bare(candidate) == bare(etag),
                    None => false,
                }),
        )
    };
    if listed("if-match", true) == Some(false) {
        return Some(412);
    }
    if let Some(date) = request.header("if-unmodified-since")
        && plan.last_modified_value().is_some_and(|modified| modified != date)
    {
        return Some(412);
    }
    if listed("if-none-match", false) == Some(true) {
        return Some(304);
    }
    None
}

struct Head(Vec<u8>);

impl Head {
    fn new(status: u16, close: bool) -> Self {
        let mut head = Self(format!("HTTP/1.1 {status} {}\r\n", reason(status)).into_bytes());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        head.add("Date", crate::http::http_date(now.as_secs()));
        head.add("Server", "ldm-testserver");
        head.add("Connection", if close { "close" } else { "keep-alive" });
        head
    }

    fn add(&mut self, name: &str, value: impl std::fmt::Display) {
        self.add_raw(name, value.to_string().as_bytes());
    }

    fn add_raw(&mut self, name: &str, value: &[u8]) {
        self.0.extend_from_slice(name.as_bytes());
        self.0.extend_from_slice(b": ");
        self.0.extend_from_slice(value);
        self.0.extend_from_slice(b"\r\n");
    }

    fn finish(mut self) -> Vec<u8> {
        self.0.extend_from_slice(b"\r\n");
        self.0
    }
}

fn peer_has_closed(stream: &TcpStream) -> bool {
    // Does not wait, because Tokio's sockets never do.
    match recv(stream, &mut [0u8; 1], RecvFlags::PEEK) {
        Ok((_, received)) => received == 0,
        Err(error) => error != rustix::io::Errno::AGAIN && error != rustix::io::Errno::INTR,
    }
}

fn reset(stream: &TcpStream) {
    let _ = sockopt::set_socket_linger(stream, Some(Duration::ZERO));
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
