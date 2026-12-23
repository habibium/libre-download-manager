//! Torrents of reproducible contents, and a tracker that stays on this computer.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};

use sha1::{Digest, Sha1};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::task::JoinHandle;

use crate::Content;

#[derive(Debug, Clone)]
pub struct TestTorrent {
    pub name: String,
    /// `None` for a single file of that name.
    pub files: Vec<TestFile>,
    pub is_file: bool,
    pub piece_length: u32,
    pub is_private: bool,
    pub trackers: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TestFile {
    pub path: Vec<String>,
    /// Zeros instead of the content, and marked as such.
    pub is_padding: bool,
    pub content: Content,
}

impl TestTorrent {
    pub fn file(name: &str, content: Content) -> Self {
        let file = TestFile { path: vec![name.to_owned()], is_padding: false, content };
        Self { files: vec![file], is_file: true, ..Self::folder(name, &[]) }
    }

    /// `/` divides the parts of a path.
    pub fn folder(name: &str, files: &[(&str, Content)]) -> Self {
        let file = |&(path, content): &(&str, Content)| TestFile {
            path: path.split('/').map(str::to_owned).collect(),
            is_padding: false,
            content,
        };
        Self {
            name: name.to_owned(),
            files: files.iter().map(file).collect(),
            is_file: false,
            piece_length: 64 * 1024,
            is_private: false,
            trackers: Vec::new(),
        }
    }

    pub fn piece_length(mut self, bytes: u32) -> Self {
        self.piece_length = bytes;
        self
    }

    pub fn private(mut self) -> Self {
        self.is_private = true;
        self
    }

    pub fn tracker(mut self, url: impl Into<String>) -> Self {
        self.trackers.push(url.into());
        self
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.content.size).sum()
    }

    /// The part that the info hash covers.
    pub fn info(&self) -> Vec<u8> {
        let mut info = b"d".to_vec();
        if self.is_file {
            info.extend(format!("6:lengthi{}e", self.size()).bytes());
        } else {
            info.extend(b"5:filesl");
            for file in &self.files {
                info.extend(if file.is_padding { &b"d4:attr1:p"[..] } else { b"d" });
                info.extend(format!("6:lengthi{}e4:pathl", file.content.size).bytes());
                file.path.iter().for_each(|part| text(part.as_bytes(), &mut info));
                info.extend(b"ee");
            }
            info.push(b'e');
        }
        info.extend(b"4:name");
        text(self.name.as_bytes(), &mut info);
        info.extend(format!("12:piece lengthi{}e6:pieces", self.piece_length).bytes());
        text(&self.hashes(), &mut info);
        if self.is_private {
            info.extend(b"7:privatei1e");
        }
        info.push(b'e');
        info
    }

    pub fn content(&self) -> Vec<u8> {
        let mut content = b"d".to_vec();
        if !self.trackers.is_empty() {
            content.extend(b"13:announce-listl");
            for tracker in &self.trackers {
                content.push(b'l');
                text(tracker.as_bytes(), &mut content);
                content.push(b'e');
            }
            content.push(b'e');
        }
        content.extend(b"4:info");
        content.extend(self.info());
        content.push(b'e');
        content
    }

    pub fn base64(&self) -> String {
        base64(&self.content())
    }

    pub fn info_hash(&self) -> [u8; 20] {
        Sha1::digest(self.info()).into()
    }

    pub fn hash_text(&self) -> String {
        self.info_hash().iter().fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
    }

    /// Only its trackers lead to other users.
    pub fn magnet(&self) -> String {
        let mut link = format!("magnet:?xt=urn:btih:{}", self.hash_text());
        for tracker in &self.trackers {
            let _ = write!(link, "&tr={}", tracker.replace(':', "%3A").replace('/', "%2F"));
        }
        link
    }

    pub fn piece(&self, index: u32) -> Vec<u8> {
        let start = u64::from(index) * u64::from(self.piece_length);
        self.bytes(start, (start + u64::from(self.piece_length)).min(self.size()))
    }

    fn bytes(&self, start: u64, end: u64) -> Vec<u8> {
        let (mut bytes, mut offset) = (Vec::with_capacity((end - start) as usize), 0);
        for file in &self.files {
            let (from, to) = (start.max(offset), end.min(offset + file.content.size));
            if from < to && file.is_padding {
                bytes.resize(bytes.len() + (to - from) as usize, 0);
            } else if from < to {
                bytes.extend(file.content.bytes(from - offset, to - offset));
            }
            offset += file.content.size;
        }
        bytes
    }

    fn hashes(&self) -> Vec<u8> {
        let pieces = self.size().div_ceil(u64::from(self.piece_length));
        (0..pieces as u32).flat_map(|piece| <[u8; 20]>::from(Sha1::digest(self.piece(piece)))).collect()
    }

    /// As a finished download below `directory`.
    pub fn write_files(&self, directory: &Path) {
        for file in self.files.iter().filter(|file| !file.is_padding) {
            let path = self.path(directory, file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file.content.bytes(0, file.content.size)).unwrap();
        }
    }

    #[track_caller]
    pub fn assert_files(&self, directory: &Path) {
        for file in self.files.iter().filter(|file| !file.is_padding) {
            file.content.assert_file(&self.path(directory, file));
        }
    }

    fn path(&self, directory: &Path, file: &TestFile) -> std::path::PathBuf {
        let folder = if self.is_file { directory.to_owned() } else { directory.join(&self.name) };
        file.path.iter().fold(folder, |path, part| path.join(part))
    }
}

fn text(bytes: &[u8], output: &mut Vec<u8>) {
    output.extend(format!("{}:", bytes.len()).bytes());
    output.extend(bytes);
}

pub fn base64(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let bits =
            chunk.iter().fold(0u32, |bits, &byte| bits << 8 | u32::from(byte)) << (8 * (3 - chunk.len()));
        for index in 0..4 {
            let digit = ALPHABET[(bits >> (18 - 6 * index) & 63) as usize];
            output.push(if index <= chunk.len() { char::from(digit) } else { '=' });
        }
    }
    output
}

/// What a client told the tracker.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Announce {
    pub info_hash: Vec<u8>,
    /// `started`, `completed`, `stopped`, or empty.
    pub event: String,
    pub port: u16,
    pub uploaded: u64,
    pub downloaded: u64,
    pub left: u64,
    pub user_agent: String,
}

/// Speaks HTTP and UDP on the same port, and tells every client about all others.
pub struct Tracker {
    port: u16,
    state: Arc<Mutex<TrackerState>>,
    tasks: Vec<JoinHandle<()>>,
}

#[derive(Default)]
struct TrackerState {
    peers: HashMap<Vec<u8>, Vec<SocketAddr>>,
    announces: Vec<Announce>,
    failure: Option<String>,
    interval: u32,
}

impl Tracker {
    pub async fn start() -> Self {
        let (tcp, udp) = loop {
            let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            if let Ok(udp) = UdpSocket::bind(tcp.local_addr().unwrap()).await {
                break (tcp, udp);
            }
        };
        let port = tcp.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(TrackerState { interval: 1800, ..TrackerState::default() }));
        let tasks =
            vec![tokio::spawn(serve_http(tcp, state.clone())), tokio::spawn(serve_udp(udp, state.clone()))];
        Self { port, state, tasks }
    }

    pub fn http(&self) -> String {
        format!("http://127.0.0.1:{}/announce", self.port)
    }

    pub fn udp(&self) -> String {
        format!("udp://127.0.0.1:{}/announce", self.port)
    }

    /// A magnet link that leads to these users.
    pub fn magnet(&self, torrent: &TestTorrent, peers: &[SocketAddr]) -> String {
        peers.iter().for_each(|peer| self.add_peer(torrent, *peer));
        torrent.clone().tracker(self.http()).magnet()
    }

    pub fn add_peer(&self, torrent: &TestTorrent, peer: SocketAddr) {
        self.state.lock().unwrap().peers.entry(torrent.info_hash().to_vec()).or_default().push(peer);
    }

    /// Refuses everybody with this message.
    pub fn fail(&self, message: Option<&str>) {
        self.state.lock().unwrap().failure = message.map(str::to_owned);
    }

    pub fn announces(&self) -> Vec<Announce> {
        self.state.lock().unwrap().announces.clone()
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.tasks.iter().for_each(JoinHandle::abort);
    }
}

impl TrackerState {
    /// The other peers of this torrent.
    fn announce(&mut self, announce: Announce, from: IpAddr) -> Vec<SocketAddr> {
        let peer = SocketAddr::new(from, announce.port);
        let peers = self.peers.entry(announce.info_hash.clone()).or_default();
        let others = peers.iter().copied().filter(|other| *other != peer).collect();
        peers.retain(|other| *other != peer);
        if announce.event != "stopped" && announce.port != 0 {
            peers.push(peer);
        }
        self.announces.push(announce);
        others
    }
}

fn compact(peers: &[SocketAddr]) -> Vec<u8> {
    let v4 = peers.iter().filter_map(|peer| match peer {
        SocketAddr::V4(peer) => Some(peer),
        SocketAddr::V6(_) => None,
    });
    v4.flat_map(|peer| [&peer.ip().octets()[..], &peer.port().to_be_bytes()].concat()).collect()
}

async fn serve_http(listener: TcpListener, state: Arc<Mutex<TrackerState>>) {
    while let Ok((mut stream, from)) = listener.accept().await {
        let state = state.clone();
        tokio::spawn(async move {
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                match stream.read(&mut buffer).await {
                    Ok(read @ 1..) => request.extend(&buffer[..read]),
                    _ => return,
                }
            }
            let head = String::from_utf8_lossy(&request).into_owned();
            let query = head
                .split(' ')
                .nth(1)
                .and_then(|target| target.split_once('?'))
                .map_or("", |(_, query)| query);
            let agent = head.lines().find_map(|line| {
                line.split_once(": ").filter(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
            });
            let announce = parse_query(query, agent.map_or("", |(_, agent)| agent));
            let body = {
                let mut state = state.lock().unwrap();
                match state.failure.clone() {
                    Some(failure) => {
                        state.announces.push(announce);
                        format!("d14:failure reason{}:{failure}e", failure.len()).into_bytes()
                    }
                    None => {
                        let peers = compact(&state.announce(announce, from.ip()));
                        let mut body = format!("d8:intervali{}e5:peers", state.interval).into_bytes();
                        text(&peers, &mut body);
                        body.push(b'e');
                        body
                    }
                }
            };
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(&[head.as_bytes(), &body].concat()).await;
        });
    }
}

fn parse_query(query: &str, user_agent: &str) -> Announce {
    let mut announce = Announce { user_agent: user_agent.trim().to_owned(), ..Announce::default() };
    for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
        let number = || value.parse().unwrap_or(0);
        match key {
            "info_hash" => announce.info_hash = decode(value),
            "event" => announce.event = value.to_owned(),
            "port" => announce.port = number() as u16,
            "uploaded" => announce.uploaded = number(),
            "downloaded" => announce.downloaded = number(),
            "left" => announce.left = number(),
            _ => {}
        }
    }
    announce
}

fn decode(text: &str) -> Vec<u8> {
    let (mut bytes, mut rest) = (Vec::new(), text.as_bytes());
    while let [first, tail @ ..] = rest {
        let escaped = tail.get(..2).filter(|_| *first == b'%').and_then(|hex| std::str::from_utf8(hex).ok());
        match escaped.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => (bytes.push(byte), rest = &tail[2..]),
            None => (bytes.push(*first), rest = tail),
        };
    }
    bytes
}

async fn serve_udp(socket: UdpSocket, state: Arc<Mutex<TrackerState>>) {
    const CONNECTION: u64 = 0x1234_5678_9abc_def0;
    let mut buffer = [0; 2048];
    loop {
        let Ok((length, from)) = socket.recv_from(&mut buffer).await else { continue };
        let packet = &buffer[..length];
        let number =
            |at: usize, size: usize| packet[at..at + size].iter().fold(0u64, |n, &b| n << 8 | u64::from(b));
        if length < 16 {
            continue;
        }
        let transaction = &packet[12..16];
        let answer = match number(8, 4) {
            0 => [&[0; 4][..], transaction, &CONNECTION.to_be_bytes()].concat(),
            1 if length >= 98 && number(0, 8) == CONNECTION => {
                let events = ["", "completed", "started", "stopped"];
                let announce = Announce {
                    info_hash: packet[16..36].to_vec(),
                    downloaded: number(56, 8),
                    left: number(64, 8),
                    uploaded: number(72, 8),
                    event: events[number(80, 4) as usize % 4].to_owned(),
                    port: number(96, 2) as u16,
                    user_agent: String::new(),
                };
                let mut state = state.lock().unwrap();
                match state.failure.clone() {
                    Some(failure) => [&3u32.to_be_bytes()[..], transaction, failure.as_bytes()].concat(),
                    None => {
                        let peers = compact(&state.announce(announce, from.ip()));
                        let numbers = [1, 1].map(u32::to_be_bytes).concat();
                        let interval = state.interval.to_be_bytes();
                        [&1u32.to_be_bytes()[..], transaction, &interval, &numbers, &peers].concat()
                    }
                }
            }
            _ => continue,
        };
        let _ = socket.send_to(&answer, from).await;
    }
}
