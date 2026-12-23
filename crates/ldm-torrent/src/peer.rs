//! The connection to one other user.

use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ldm_engine::TorrentTraffic;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc};
use tokio::time::timeout;

use crate::metainfo::{BLOCK, Hash, Metainfo};
use crate::picker::{Block, PeerId};
use crate::storage::Storage;
use crate::wire::{
    HANDSHAKE, Handshake, Introduction, METADATA, Message, Metadata, PEX, Request, client_from_id, pex_peers,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Others say something every two minutes at least.
const SILENCE: Duration = Duration::from_secs(150);
const KEEP_ALIVE: Duration = Duration::from_secs(100);
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);
/// Bundles of messages for somebody who does not read them.
const MAX_WAITING: usize = 256;
/// Requests that we keep for each user.
pub const MAX_REQUESTS: usize = 250;
const READ_BUFFER: usize = 8 * 1024;

/// What both sides of the connection and the torrent share.
pub struct Link {
    pub id: PeerId,
    pub address: SocketAddr,
    pub is_incoming: bool,
    pub is_fast: bool,
    pub client: Mutex<String>,
    pub received: AtomicU64,
    pub sent: AtomicU64,
    pub speed: AtomicU64,
    pub upload_speed: AtomicU64,
    /// Pieces that they have.
    pub pieces: AtomicU32,
    /// Held up by our own limits, which is not their fault.
    pub is_waiting: AtomicBool,
    pub is_choked: AtomicBool,
    /// Blocks we have asked for and not got. Never reset, so nobody can send more than was wanted.
    pub owed: AtomicI64,
    metadata_id: AtomicU8,
    pub pex_id: AtomicU8,
    uploads: Mutex<VecDeque<Request>>,
    has_uploads: Notify,
    messages: mpsc::Sender<Vec<u8>>,
}

pub enum Event {
    Introduced(Introduction),
    Message(Message),
    Data { block: Block, data: Vec<u8>, permit: OwnedSemaphorePermit },
    Found(Vec<SocketAddr>),
    Gone,
}

pub type Events = mpsc::Sender<(PeerId, Event)>;

impl Link {
    pub fn new(
        id: PeerId,
        address: SocketAddr,
        is_incoming: bool,
        is_fast: bool,
        peer_id: &Hash,
    ) -> (Arc<Self>, mpsc::Receiver<Vec<u8>>) {
        let (messages, receiver) = mpsc::channel(MAX_WAITING);
        let link = Self {
            id,
            address,
            is_incoming,
            is_fast,
            client: Mutex::new(client_from_id(peer_id)),
            received: AtomicU64::new(0),
            sent: AtomicU64::new(0),
            speed: AtomicU64::new(0),
            upload_speed: AtomicU64::new(0),
            pieces: AtomicU32::new(0),
            is_waiting: AtomicBool::new(false),
            is_choked: AtomicBool::new(true),
            owed: AtomicI64::new(0),
            metadata_id: AtomicU8::new(0),
            pex_id: AtomicU8::new(0),
            uploads: Mutex::default(),
            has_uploads: Notify::new(),
            messages,
        };
        (Arc::new(link), receiver)
    }

    /// Fails if they do not read what they get.
    #[must_use]
    pub fn send(&self, messages: &[Message]) -> bool {
        let mut bytes = Vec::new();
        messages.iter().for_each(|message| message.encode(&mut bytes));
        self.send_bytes(bytes)
    }

    #[must_use]
    pub fn send_bytes(&self, bytes: Vec<u8>) -> bool {
        self.messages.try_send(bytes).is_ok()
    }

    /// Stops sending data, and says so for every request that stays unanswered.
    #[must_use]
    pub fn choke(&self) -> bool {
        self.is_choked.store(true, Ordering::Relaxed);
        let dropped = std::mem::take(&mut *self.uploads.lock().unwrap());
        let rejects = dropped.into_iter().filter(|_| self.is_fast).map(Message::Reject);
        self.send(&std::iter::once(Message::Choke).chain(rejects).collect::<Vec<_>>())
    }

    #[must_use]
    pub fn unchoke(&self) -> bool {
        self.is_choked.store(false, Ordering::Relaxed);
        self.send(&[Message::Unchoke])
    }

    fn reject(&self, request: Request) -> bool {
        !self.is_fast || self.send(&[Message::Reject(request)])
    }
}

/// Calls somebody and exchanges greetings.
pub async fn call(address: SocketAddr, own: Handshake) -> io::Result<(TcpStream, Handshake)> {
    let nobody = || io::Error::from(io::ErrorKind::ConnectionRefused);
    let mut stream = timeout(CONNECT_TIMEOUT, TcpStream::connect(address)).await.map_err(|_| nobody())??;
    let greet = async {
        stream.write_all(&own.encode()).await?;
        let mut answer = [0; HANDSHAKE];
        stream.read_exact(&mut answer).await?;
        Ok::<_, io::Error>(answer)
    };
    let answer = timeout(HANDSHAKE_TIMEOUT, greet).await.map_err(|_| nobody())??;
    let handshake = Handshake::decode(&answer).ok_or_else(nobody)?;
    if handshake.info_hash != own.info_hash || handshake.peer_id == own.peer_id {
        return Err(nobody());
    }
    Ok((stream, handshake))
}

pub struct Conversation {
    pub link: Arc<Link>,
    pub meta: Arc<Metainfo>,
    pub storage: Arc<Storage>,
    pub traffic: Arc<TorrentTraffic>,
    pub buffered: Arc<Semaphore>,
    pub events: Events,
}

impl Conversation {
    /// Until one side has enough.
    pub async fn run(self, stream: TcpStream, messages: mpsc::Receiver<Vec<u8>>) {
        // Fails only on exotic sockets, and costs nothing but latency then.
        let _ = stream.set_nodelay(true);
        let (input, output) = stream.into_split();
        tokio::select! {
            _ = self.listen(input) => {}
            _ = self.speak(output, messages) => {}
        }
        let _ = self.events.send((self.link.id, Event::Gone)).await;
    }

    pub async fn listen(&self, input: impl AsyncRead + Unpin) -> io::Result<()> {
        let mut input = BufReader::with_capacity(READ_BUFFER, input);
        let gone = || io::Error::from(io::ErrorKind::ConnectionAborted);
        let mut metadata_requests = 0;
        loop {
            let message = timeout(SILENCE, Message::read(&mut input)).await.map_err(|_| gone())??;
            let event = match message {
                Message::KeepAlive | Message::Other => continue,
                Message::Piece { piece, offset, length } => {
                    self.take_data(&mut input, Request { piece, offset, length }).await?
                }
                Message::Request(request) => {
                    self.take_request(request).then_some(()).ok_or_else(gone)?;
                    continue;
                }
                Message::Cancel(request) => {
                    let mut uploads = self.link.uploads.lock().unwrap();
                    let before = uploads.len();
                    uploads.retain(|other| *other != request);
                    let was_waiting = uploads.len() < before;
                    drop(uploads);
                    if was_waiting && !self.link.reject(request) {
                        return Err(gone());
                    }
                    continue;
                }
                Message::Extended(0, payload) => {
                    let Some(introduction) = Introduction::decode(&payload) else { continue };
                    if !introduction.client.is_empty() {
                        *self.link.client.lock().unwrap() = introduction.client.clone();
                    }
                    self.link.metadata_id.store(introduction.metadata, Ordering::Relaxed);
                    self.link.pex_id.store(introduction.pex, Ordering::Relaxed);
                    Event::Introduced(introduction)
                }
                Message::Extended(METADATA, payload) => {
                    // Twice should be enough for everybody.
                    if metadata_requests <= self.meta.info.len() / BLOCK as usize * 2 + 2
                        && let Some(Metadata::Request(piece)) = Metadata::decode(&payload)
                    {
                        metadata_requests += 1;
                        self.send_metadata(piece).await.then_some(()).ok_or_else(gone)?;
                    }
                    continue;
                }
                Message::Extended(PEX, payload) if !self.meta.is_private => Event::Found(pex_peers(&payload)),
                Message::Extended(..) => continue,
                message => Event::Message(message),
            };
            self.events.send((self.link.id, event)).await.map_err(|_| gone())?;
        }
    }

    async fn take_data(&self, input: &mut (impl AsyncRead + Unpin), part: Request) -> io::Result<Event> {
        let nonsense = || io::Error::from(io::ErrorKind::InvalidData);
        let block = part.block();
        let is_block = part.piece < self.meta.pieces()
            && part.offset.is_multiple_of(BLOCK)
            && block.index < self.meta.blocks(part.piece)
            && part.length == self.meta.block_size(part.piece, block.index);
        if !is_block || self.link.owed.fetch_sub(1, Ordering::Relaxed) <= 0 {
            return Err(nonsense());
        }
        self.link.is_waiting.store(true, Ordering::Relaxed);
        let permit = self.buffered.clone().acquire_owned().await.map_err(io::Error::other)?;
        self.link.is_waiting.store(false, Ordering::Relaxed);
        let mut data = vec![0; part.length as usize];
        timeout(SILENCE, input.read_exact(&mut data)).await??;
        self.link.received.fetch_add(u64::from(part.length), Ordering::Relaxed);
        self.link.is_waiting.store(true, Ordering::Relaxed);
        self.traffic.receive(data.len()).await;
        self.link.is_waiting.store(false, Ordering::Relaxed);
        Ok(Event::Data { block, data, permit })
    }

    fn take_request(&self, request: Request) -> bool {
        let is_valid = request.piece < self.meta.pieces()
            && (1..=BLOCK).contains(&request.length)
            && u64::from(request.offset) + u64::from(request.length)
                <= u64::from(self.meta.piece_size(request.piece));
        if !is_valid {
            return false;
        }
        if self.link.is_choked.load(Ordering::Relaxed) || !self.storage.has(request.piece) {
            return self.link.reject(request);
        }
        let mut uploads = self.link.uploads.lock().unwrap();
        if uploads.len() >= MAX_REQUESTS * 2 {
            return false;
        }
        uploads.push_back(request);
        self.link.has_uploads.notify_one();
        true
    }

    async fn send_metadata(&self, piece: u32) -> bool {
        let id = self.link.metadata_id.load(Ordering::Relaxed);
        if id == 0 {
            return true;
        }
        let info = &self.meta.info;
        let start = (piece as usize).saturating_mul(BLOCK as usize);
        // Members of a private community got it from there.
        let answer = match info.get(start..info.len().min(start.saturating_add(BLOCK as usize))) {
            Some(data) if !data.is_empty() && !self.meta.is_private => Metadata::Data { piece, data },
            _ => Metadata::Reject,
        };
        let payload = answer.encode(info.len());
        self.traffic.send(payload.len()).await;
        self.link.send(&[Message::Extended(id, payload)])
    }

    async fn speak(
        &self,
        mut output: OwnedWriteHalf,
        mut messages: mpsc::Receiver<Vec<u8>>,
    ) -> io::Result<()> {
        // Goes on while other messages are sent, since the limit may hold it up for long.
        let mut upload = Box::pin(self.next_upload());
        loop {
            let (bytes, uploaded) = tokio::select! {
                biased;
                message = messages.recv() => {
                    let Some(mut bytes) = message else { return Ok(()) };
                    while let Ok(more) = messages.try_recv() {
                        bytes.extend(more);
                    }
                    (bytes, 0)
                }
                data = &mut upload => {
                    let (bytes, length) = data?;
                    upload.set(self.next_upload());
                    (bytes, length)
                }
                () = tokio::time::sleep(KEEP_ALIVE) => (vec![0; 4], 0),
            };
            timeout(WRITE_TIMEOUT, output.write_all(&bytes)).await??;
            self.link.sent.fetch_add(uploaded, Ordering::Relaxed);
        }
    }

    async fn next_upload(&self) -> io::Result<(Vec<u8>, u64)> {
        loop {
            let changed = self.link.has_uploads.notified();
            let next = self.link.uploads.lock().unwrap().pop_front();
            let Some(request) = next else {
                changed.await;
                continue;
            };
            let Request { piece, offset, length } = request;
            self.traffic.send(length as usize).await;
            let storage = self.storage.clone();
            let bytes = crate::disk::blocking(move || {
                let mut bytes = Vec::with_capacity(13 + length as usize);
                Message::Piece { piece, offset, length }.encode(&mut bytes);
                bytes.resize(13 + length as usize, 0);
                let is_there = storage.read_for_others(piece, offset, &mut bytes[13..])?;
                Ok(is_there.then_some(bytes))
            });
            if let Some(bytes) = bytes.await? {
                return Ok((bytes, u64::from(length)));
            }
            if !self.link.reject(request) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
        }
    }
}
