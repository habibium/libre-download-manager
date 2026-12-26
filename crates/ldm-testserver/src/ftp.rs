//! FTP server that misbehaves on request.

use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;
use tokio::time::{sleep_until, timeout};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::{HandshakeKind, ServerConfig};

use crate::content::Content;
use crate::resource::Times;

#[derive(Clone)]
pub struct FtpOptions {
    /// Without one, everybody may come in as `anonymous`.
    pub login: Option<(String, String)>,
    /// More sessions than that are refused with `full_code`, at the greeting for 421 and at the login
    /// for others.
    pub max_sessions: Option<usize>,
    pub full_code: u16,
    /// The folder in which a login begins.
    pub home: String,
    pub has_size: bool,
    pub has_rest: bool,
    pub has_epsv: bool,
    pub has_mlsd: bool,
    pub has_utf8: bool,
    /// Tells the length when a file begins, as some do instead of `SIZE`.
    pub tells_length: bool,
    /// Nobody answers at the ports that `EPSV` names.
    pub blocks_epsv: bool,
    /// Bytes per second and connection; `0` means unlimited.
    pub throttle: u64,
    /// Closes the connection of a file after so many bytes.
    pub drop_after: Option<(u64, Times)>,
    /// Never says that a file is complete.
    pub is_silent_at_end: bool,
    /// Answers to an interrupted file twice.
    pub says_twice: bool,
    /// Closes sessions on which nothing happens.
    pub idle_timeout: Option<Duration>,
    pub tls: Option<Arc<ServerConfig>>,
    /// Encrypted from the start, instead of after `AUTH TLS`.
    pub is_implicit: bool,
}

impl Default for FtpOptions {
    fn default() -> Self {
        Self {
            login: None,
            max_sessions: None,
            full_code: 421,
            home: "/".into(),
            has_size: true,
            has_rest: true,
            has_epsv: true,
            has_mlsd: true,
            has_utf8: true,
            tells_length: true,
            blocks_epsv: false,
            throttle: 0,
            drop_after: None,
            is_silent_at_end: false,
            says_twice: false,
            idle_timeout: None,
            tls: None,
            is_implicit: false,
        }
    }
}

#[derive(Clone, Copy)]
struct File {
    content: Content,
    /// As `MDTM` writes it.
    modified: u64,
}

pub struct FtpServer {
    shared: Arc<Shared>,
    address: SocketAddr,
    runtime: Option<Runtime>,
}

struct Shared {
    options: Mutex<FtpOptions>,
    /// By their whole path. Names need not be UTF-8.
    files: Mutex<BTreeMap<Vec<u8>, File>>,
    commands: Mutex<Vec<String>>,
    sessions: AtomicUsize,
    peak: AtomicUsize,
    logins: AtomicUsize,
    /// Of connections for files that did not continue the session of their commands.
    strangers: AtomicUsize,
}

impl FtpServer {
    pub fn start(options: FtpOptions) -> Self {
        let runtime = crate::new_runtime();
        let (listener, address) = crate::listen();
        let shared = Arc::new(Shared {
            options: Mutex::new(options),
            files: Mutex::default(),
            commands: Mutex::default(),
            sessions: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            logins: AtomicUsize::new(0),
            strangers: AtomicUsize::new(0),
        });
        let server = shared.clone();
        runtime.spawn(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            while let Ok((stream, _)) = listener.accept().await {
                let shared = server.clone();
                tokio::spawn(async move {
                    let _counted = Counted::new(&shared);
                    let _ = shared.serve(stream).await;
                });
            }
        });
        Self { shared, address, runtime: Some(runtime) }
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    pub fn url(&self, path: &str) -> String {
        format!("ftp://{}{path}", self.address)
    }

    /// Replaces whatever was there, which gets another time.
    pub fn file(&self, path: impl Into<Vec<u8>>, content: Content) {
        let mut files = lock(&self.shared.files);
        let path = path.into();
        let modified = files.get(&path).map_or(20_240_131_120_000, |file| file.modified + 1);
        files.insert(path, File { content, modified });
    }

    pub fn remove(&self, path: &str) {
        lock(&self.shared.files).remove(path.as_bytes());
    }

    pub fn update(&self, change: impl FnOnce(&mut FtpOptions)) {
        change(&mut lock(&self.shared.options));
    }

    /// Without passwords.
    pub fn commands(&self) -> Vec<String> {
        lock(&self.shared.commands).clone()
    }

    pub fn count(&self, command: &str) -> usize {
        self.commands().iter().filter(|line| line.starts_with(command)).count()
    }

    pub fn peak_sessions(&self) -> usize {
        self.shared.peak.load(Ordering::SeqCst)
    }

    pub fn logins(&self) -> usize {
        self.shared.logins.load(Ordering::SeqCst)
    }

    pub fn strangers(&self) -> usize {
        self.shared.strangers.load(Ordering::SeqCst)
    }
}

impl Drop for FtpServer {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

struct Counted<'a>(&'a Shared);

impl<'a> Counted<'a> {
    fn new(shared: &'a Shared) -> Self {
        shared.sessions.fetch_add(1, Ordering::SeqCst);
        Self(shared)
    }
}

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.sessions.fetch_sub(1, Ordering::SeqCst);
    }
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

struct Session {
    control: BufReader<Box<dyn Stream>>,
    is_encrypted: bool,
    protects_files: bool,
    folder: Vec<u8>,
    username: String,
    is_in: bool,
    offset: u64,
    listener: Option<TcpListener>,
}

impl Session {
    async fn say(&mut self, text: &str) -> io::Result<()> {
        self.control.write_all(format!("{text}\r\n").as_bytes()).await?;
        self.control.flush().await
    }

    fn path(&self, name: &[u8]) -> Vec<u8> {
        match name {
            [b'/', ..] => name.to_vec(),
            _ if self.folder == b"/" => [b"/", name].concat(),
            _ => [&self.folder[..], b"/", name].concat(),
        }
    }
}

impl Shared {
    async fn serve(&self, stream: TcpStream) -> io::Result<()> {
        let options = lock(&self.options).clone();
        let is_implicit = options.tls.is_some() && options.is_implicit;
        let stream: Box<dyn Stream> = match &options.tls {
            Some(config) if is_implicit => Box::new(TlsAcceptor::from(config.clone()).accept(stream).await?),
            _ => Box::new(stream),
        };
        let mut session = Session {
            control: BufReader::new(stream),
            is_encrypted: is_implicit,
            protects_files: false,
            folder: options.home.clone().into(),
            username: String::new(),
            is_in: false,
            offset: 0,
            listener: None,
        };
        let is_full = options.max_sessions.is_some_and(|max| self.sessions.load(Ordering::SeqCst) > max);
        if is_full && options.full_code == 421 {
            return session.say("421 There are too many connections from your internet address.").await;
        }
        if !is_full {
            self.peak.fetch_max(self.sessions.load(Ordering::SeqCst), Ordering::SeqCst);
        }
        session.say("220-Welcome\r\n to the test\r\n220 Ready").await?;
        loop {
            let options = lock(&self.options).clone();
            let mut line = Vec::new();
            let reading = session.control.read_until(b'\n', &mut line);
            match options.idle_timeout {
                Some(patience) => match timeout(patience, reading).await {
                    Ok(read) => read?,
                    Err(_) => return session.say("421 Timeout").await,
                },
                None => reading.await?,
            };
            if line.is_empty() {
                return Ok(());
            }
            let line = line.trim_ascii_end();
            let end = line.iter().position(|&byte| byte == b' ').unwrap_or(line.len());
            let command = String::from_utf8_lossy(&line[..end]).to_ascii_uppercase();
            let argument = line.get(end + 1..).unwrap_or_default().to_vec();
            let shown = if command == "PASS" { "***".into() } else { String::from_utf8_lossy(&argument) };
            lock(&self.commands).push(format!("{command} {shown}").trim_end().to_owned());
            if command == "QUIT" {
                return session.say("221 Bye").await;
            }
            if command == "AUTH" {
                let Some(config) = options.tls.clone().filter(|_| !session.is_encrypted) else {
                    session.say("502 No encryption here").await?;
                    continue;
                };
                session.say("234 Go ahead").await?;
                let acceptor = TlsAcceptor::from(config);
                let stream = Box::new(acceptor.accept(session.control.into_inner()).await?);
                session.control = BufReader::new(stream);
                session.is_encrypted = true;
                continue;
            }
            self.answer(&mut session, &options, &command, argument, is_full).await?;
        }
    }

    async fn answer(
        &self,
        session: &mut Session,
        options: &FtpOptions,
        command: &str,
        argument: Vec<u8>,
        is_full: bool,
    ) -> io::Result<()> {
        let text = String::from_utf8_lossy(&argument).into_owned();
        match command {
            "USER" if options.tls.is_some() && !session.is_encrypted => {
                session.say("530 Only over a secure connection").await
            }
            "USER" => {
                session.username = text;
                session.say("331 And the password?").await
            }
            "PASS" => {
                let is_right = match &options.login {
                    Some((name, password)) => *name == session.username && *password == text,
                    None => session.username == "anonymous",
                };
                if is_full {
                    return session
                        .say(&format!(
                            "{} Sorry, the maximum number of clients (1) are connected.",
                            options.full_code
                        ))
                        .await;
                }
                if !is_right {
                    // As careless as some real ones.
                    return session.say(&format!("530 Login incorrect: PASS {text}")).await;
                }
                session.is_in = true;
                self.logins.fetch_add(1, Ordering::SeqCst);
                session.say("230 Come in").await
            }
            _ if !session.is_in && !matches!(command, "FEAT" | "PBSZ" | "PROT") => {
                session.say("530 Please log in").await
            }
            "TYPE" | "PBSZ" | "OPTS" | "NOOP" => session.say("200 Fine").await,
            "PROT" => {
                session.protects_files = argument == b"P";
                session.say("200 Fine").await
            }
            "FEAT" => {
                let utf8 = if options.has_utf8 { " UTF8\r\n" } else { "" };
                session.say(&format!("211-Features:\r\n REST STREAM\r\n{utf8}211 End")).await
            }
            "PWD" => {
                let folder = String::from_utf8_lossy(&session.folder).into_owned();
                session.say(&format!("257 \"{folder}\" is where you are")).await
            }
            "SIZE" | "MDTM" if !options.has_size => session.say("502 Unknown command").await,
            "SIZE" => match self.file(&session.path(&argument)) {
                Some(file) => session.say(&format!("213 {}", file.content.size)).await,
                None => session.say("550 Could not get file size.").await,
            },
            "MDTM" => match self.file(&session.path(&argument)) {
                Some(file) => session.say(&format!("213 {}", file.modified)).await,
                None => session.say("550 Could not get file modification time.").await,
            },
            "REST" if !options.has_rest => session.say("502 Unknown command").await,
            "REST" => {
                session.offset = text.parse().unwrap_or(0);
                session.say("350 Restart position accepted").await
            }
            "CWD" => {
                let path = session.path(&argument);
                let inside = [&path[..], b"/"].concat();
                let is_folder =
                    path == b"/" || lock(&self.files).keys().any(|file| file.starts_with(&inside));
                if is_folder {
                    session.folder = path;
                    session.say("250 Changed").await
                } else {
                    session.say("550 Failed to change directory.").await
                }
            }
            "EPSV" if !options.has_epsv => session.say("500 Unknown command").await,
            "EPSV" | "PASV" => {
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
                let port = listener.local_addr()?.port();
                session.listener = (command == "PASV" || !options.blocks_epsv).then_some(listener);
                if command == "EPSV" {
                    return session.say(&format!("229 Entering Extended Passive Mode (|||{port}|)")).await;
                }
                // Wrong on purpose, as behind many routers.
                session
                    .say(&format!("227 Entering Passive Mode (10,9,8,7,{},{}).", port >> 8, port & 255))
                    .await
            }
            "RETR" | "MLSD" | "LIST" => self.send(session, options, command, &argument).await,
            _ => session.say("500 Unknown command").await,
        }
    }

    fn file(&self, path: &[u8]) -> Option<File> {
        lock(&self.files).get(path).copied()
    }

    async fn send(
        &self,
        session: &mut Session,
        options: &FtpOptions,
        command: &str,
        argument: &[u8],
    ) -> io::Result<()> {
        let offset = std::mem::take(&mut session.offset);
        let Some(listener) = session.listener.take() else { return session.say("425 Use PASV first").await };
        if command == "RETR" {
            let Some(file) = self.file(&session.path(argument)) else {
                return session.say("550 Failed to open file.").await;
            };
            let length =
                if options.tells_length { format!(" ({} bytes)", file.content.size) } else { String::new() };
            session.say(&format!("150 Opening BINARY mode data connection for a file{length}.")).await?;
            let mut data = self.data(session, options, listener).await?;
            let is_complete = send_file(&mut data, file.content, offset, options).await;
            let _ = data.shutdown().await;
            drop(data);
            if options.is_silent_at_end {
                return Ok(());
            }
            return match is_complete {
                Ok(true) => session.say("226 Transfer complete.").await,
                _ if options.says_twice => {
                    session.say("426 Failure writing network stream.\r\n226 Aborted").await
                }
                _ => session.say("426 Failure writing network stream.").await,
            };
        }
        if command == "MLSD" && !options.has_mlsd {
            return session.say("500 Unknown command").await;
        }
        session.say("150 Here comes the directory listing.").await?;
        let listing = self.listing(&session.folder, command == "MLSD");
        let mut data = self.data(session, options, listener).await?;
        data.write_all(&listing).await?;
        data.shutdown().await?;
        session.say("226 Directory send OK.").await
    }

    async fn data(
        &self,
        session: &mut Session,
        options: &FtpOptions,
        listener: TcpListener,
    ) -> io::Result<Box<dyn Stream>> {
        let (stream, _) = timeout(Duration::from_secs(10), listener.accept()).await??;
        let Some(config) = options.tls.clone().filter(|_| session.protects_files) else {
            return Ok(Box::new(stream));
        };
        let stream = TlsAcceptor::from(config).accept(stream).await?;
        if stream.get_ref().1.handshake_kind() != Some(HandshakeKind::Resumed) {
            self.strangers.fetch_add(1, Ordering::SeqCst);
        }
        Ok(Box::new(stream))
    }

    fn listing(&self, folder: &[u8], is_exact: bool) -> Vec<u8> {
        let inside = if folder == b"/" { b"/".to_vec() } else { [folder, b"/"].concat() };
        let mut entries: BTreeMap<Vec<u8>, Option<u64>> = BTreeMap::new();
        for (path, file) in lock(&self.files).iter() {
            let Some(rest) = path.strip_prefix(&inside[..]) else { continue };
            match rest.iter().position(|&byte| byte == b'/') {
                Some(end) => entries.insert(rest[..end].to_vec(), None),
                None => entries.insert(rest.to_vec(), Some(file.content.size)),
            };
        }
        let mut listing = Vec::new();
        for (name, size) in entries {
            let start = match (is_exact, size) {
                (true, Some(size)) => format!("type=file;size={size};modify=20240131120000; "),
                (true, None) => "type=dir;modify=20240131120000; ".to_owned(),
                (false, Some(size)) => format!("-rw-r--r--    1 ftp      ftp      {size:>8} Jan 31 12:00 "),
                (false, None) => "drwxr-xr-x    2 ftp      ftp          4096 Jan 31 12:00 ".to_owned(),
            };
            listing.extend([start.as_bytes(), &name, b"\r\n"].concat());
        }
        listing
    }
}

/// False if it was not sent to its end.
async fn send_file(
    data: &mut Box<dyn Stream>,
    content: Content,
    offset: u64,
    options: &FtpOptions,
) -> io::Result<bool> {
    let (mut position, mut due) = (offset, Instant::now());
    while position < content.size {
        let slice = content.slice(position);
        let mut length = slice.len();
        if let Some((after, times)) = &options.drop_after {
            let left = after.saturating_sub(position - offset);
            if left == 0 && times.take() {
                return Ok(false);
            }
            length = length.min(usize::try_from(left.max(1)).unwrap());
        }
        if options.throttle > 0 {
            length = length.min((options.throttle / 50).max(1) as usize);
            due = due.max(Instant::now() - Duration::from_millis(100))
                + Duration::from_secs_f64(length as f64 / options.throttle as f64);
            sleep_until(due.into()).await;
        }
        data.write_all(&slice[..length]).await?;
        position += length as u64;
    }
    data.flush().await?;
    Ok(true)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
