//! Gets the content behind a magnet link from users who have it (BEP 9).

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ldm_engine::Resolved;
use sha1::{Digest, Sha1};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;
use tokio::time::{Instant, interval, timeout};

use crate::CLIENT;
use crate::discovery::{Account, Discovery, Request};
use crate::metainfo::{BLOCK, Hash, InfoHash, Magnet, Metainfo, wrap};
use crate::network::Network;
use crate::peer::call;
use crate::wire::{Handshake, Introduction, MAX_METADATA, METADATA, Message, Metadata};

const MAX_PARALLEL: usize = 40;
const MAX_KNOWN: usize = 1000;
/// Somebody without the content may have it a little later.
const RETRY: Duration = Duration::from_secs(45);
const PATIENCE: Duration = Duration::from_secs(20);
/// For what several users send at once.
const MAX_MEMORY: usize = 2 * MAX_METADATA;

pub async fn resolve(network: Arc<Network>, magnet: Magnet) -> Resolved {
    let (found, mut peers) = mpsc::channel(64);
    let account = Arc::new(Account::default());
    // Unknown, but not nothing: otherwise trackers would take us for somebody who has it.
    account.left.store(1, Ordering::Relaxed);
    let request = Request {
        hash: magnet.info_hash,
        trackers: magnet.trackers.iter().map(|tracker| vec![tracker.clone()]).collect(),
        is_private: false,
        account,
        is_complete: false,
    };
    let _discovery = Discovery::start(network.clone(), request, found);
    let memory = Arc::new(Semaphore::new(MAX_MEMORY / BLOCK as usize));
    let mut known: HashMap<SocketAddr, Option<Instant>> =
        magnet.peers.iter().map(|peer| (*peer, None)).collect();
    let mut calls = JoinSet::new();
    let mut ticks = interval(Duration::from_secs(5));
    loop {
        let now = Instant::now();
        let free = known.iter_mut().filter(|(_, last)| last.is_none_or(|last| now - last > RETRY));
        for (&address, last) in free.take(MAX_PARALLEL - calls.len()) {
            *last = Some(now);
            let (peer_id, hash, memory) = (network.peer_id, magnet.info_hash, memory.clone());
            calls.spawn(async move { (address, fetch(address, peer_id, hash, memory).await) });
        }
        tokio::select! {
            Some(more) = peers.recv() => {
                for peer in more {
                    if known.len() < MAX_KNOWN {
                        known.entry(peer).or_insert(None);
                    }
                }
            }
            // Every end counts, not only the good ones: a failure makes room for the next call.
            Some(ended) = calls.join_next(), if !calls.is_empty() => {
                let Ok((address, Ok(info))) = ended else { continue };
                let mut peers = vec![address];
                peers.extend(known.into_keys().filter(|peer| *peer != address));
                return Resolved { content: wrap(&info, &magnet.trackers).into(), peers };
            }
            _ = ticks.tick() => {}
        }
    }
}

async fn fetch(
    address: SocketAddr,
    peer_id: Hash,
    hash: InfoHash,
    memory: Arc<Semaphore>,
) -> io::Result<Vec<u8>> {
    let useless = || io::Error::from(io::ErrorKind::NotFound);
    let own = Handshake { info_hash: hash, peer_id, has_extensions: true, is_fast: false, has_dht: false };
    let (mut stream, other) = call(address, own).await?;
    if !other.has_extensions {
        return Err(useless());
    }
    receive(&mut stream, hash, memory).await
}

/// After the greetings.
pub async fn receive(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    hash: InfoHash,
    memory: Arc<Semaphore>,
) -> io::Result<Vec<u8>> {
    let useless = || io::Error::from(io::ErrorKind::NotFound);
    let introduction = Introduction { client: CLIENT.into(), metadata: METADATA, ..Introduction::default() };
    let mut bytes = Vec::new();
    Message::Extended(0, introduction.encode()).encode(&mut bytes);
    stream.write_all(&bytes).await?;

    let mut parts: Vec<Option<Vec<u8>>> = Vec::new();
    let (mut size, mut missing) = (0, 0);
    let mut held = Vec::new();
    loop {
        let message = timeout(PATIENCE, Message::read(stream)).await??;
        match message {
            Message::Extended(0, payload) if parts.is_empty() => {
                let introduction = Introduction::decode(&payload).ok_or_else(useless)?;
                size =
                    introduction.metadata_size.filter(|_| introduction.metadata != 0).ok_or_else(useless)?;
                missing = size.div_ceil(BLOCK as usize);
                parts = vec![None; missing];
                let mut requests = Vec::new();
                for piece in 0..missing as u32 {
                    let request = Metadata::Request(piece).encode(0);
                    Message::Extended(introduction.metadata, request).encode(&mut requests);
                }
                stream.write_all(&requests).await?;
            }
            Message::Extended(METADATA, payload) => match Metadata::decode(&payload).ok_or_else(useless)? {
                Metadata::Data { piece, data } => {
                    let length = size.saturating_sub(piece as usize * BLOCK as usize).min(BLOCK as usize);
                    let part =
                        parts.get_mut(piece as usize).filter(|part| part.is_none()).ok_or_else(useless)?;
                    if data.len() != length {
                        return Err(useless());
                    }
                    held.push(memory.clone().try_acquire_owned().map_err(io::Error::other)?);
                    *part = Some(data.to_vec());
                    missing -= 1;
                }
                Metadata::Reject => return Err(useless()),
                Metadata::Request(_) => {}
            },
            // Data was not asked for.
            Message::Piece { .. } => return Err(useless()),
            _ => {}
        }
        if missing == 0 && !parts.is_empty() {
            let info: Vec<u8> = parts.into_iter().flatten().flatten().collect();
            let is_right = Hash::from(Sha1::digest(&info)) == hash.0;
            let is_usable = is_right && Metainfo::from_info(&info, Vec::new(), Vec::new()).is_ok();
            return is_usable.then_some(info).ok_or_else(useless);
        }
    }
}
