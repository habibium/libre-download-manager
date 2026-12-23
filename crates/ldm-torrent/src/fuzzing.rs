//! Everything that reads what strangers send, for the fuzzer and for a short run with every test.
//!
//! The release profile aborts on a panic, so a single packet could end all downloads of the user.

use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, OnceLock};
use std::task::{Context, Poll};

use ldm_engine::{TorrentHost, TorrentPhase, TorrentPlace, TorrentTraffic};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::runtime::Runtime;
use tokio::sync::{Semaphore, mpsc};

use crate::bencode::{self, Dictionary, Value};
use crate::metainfo::{BLOCK, InfoHash, Magnet, Metainfo, wrap};
use crate::peer::{Conversation, Link};
use crate::storage::{Storage, layout, state::State};
use crate::wire::{HANDSHAKE, Handshake, Introduction, Message, Metadata, compact, pex_peers};
use crate::{dht, lsd, resolve, tracker, upnp};

pub type Target = fn(&[u8]);

pub const TARGETS: [(&str, Target); 9] = [
    ("bencode", bencode),
    ("metainfo", metainfo),
    ("magnet", magnet),
    ("wire", wire),
    ("conversation", conversation),
    ("metadata", metadata),
    ("tracker", tracker),
    ("dht", dht),
    ("resume", resume),
];

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().expect("a runtime")
});

pub fn bencode(data: &[u8]) {
    let _ = bencode::raw_entry(data, "info");
    if let Some((dictionary, length)) = bencode::parse_prefix(data) {
        assert!(length <= data.len());
        let encoded = dictionary.clone().encode();
        let again = bencode::parse(&encoded).expect("our own encoding is valid");
        // Only the order of the keys may differ.
        assert_eq!(again.encode(), encoded);
    }
}

pub fn metainfo(data: &[u8]) {
    examine(Metainfo::parse(data));
    // A hash in front would keep the fuzzer from ever getting there.
    if let Ok(meta) = Metainfo::from_info(data, Vec::new(), Vec::new()) {
        assert_eq!(Metainfo::parse(&wrap(data, &[])).expect("the same info").info_hash, meta.info_hash);
        examine(Ok(meta));
    }
}

fn examine(meta: Result<Metainfo, String>) {
    let Ok(meta) = meta else { return };
    let last = meta.pieces() - 1;
    for piece in [0, last / 2, last] {
        let size = meta.piece_size(piece);
        assert!(size > 0 && meta.piece_start(piece) + u64::from(size) <= meta.total);
        let blocks = meta.blocks(piece);
        assert!((1..=BLOCK).contains(&meta.block_size(piece, blocks - 1)));
        assert_eq!(meta.hash(piece).len(), 20);
        let start = meta.piece_start(piece);
        assert!(meta.files_in(start, start + u64::from(size)).count() > 0);
    }
    assert_eq!(meta.files.iter().map(|file| file.length).sum::<u64>(), meta.total);
    assert!(meta.files.iter().all(|file| meta.pieces_of(file).end <= meta.pieces()));
    let names = layout::names(&meta, "name");
    let mut unique = std::collections::HashSet::new();
    for name in &names {
        let is_plain =
            |part: &str| !part.is_empty() && !matches!(part, "." | "..") && !part.contains(['\\', '\0', ':']);
        assert!(name.split('/').all(is_plain), "{name:?}");
        assert!(unique.insert(name.to_lowercase()), "{name:?} twice");
    }
    let facts = meta.facts();
    assert!(facts.files.len() <= meta.files.len());
}

pub fn magnet(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else { return };
    let hash = "xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a";
    for link in [text.to_owned(), format!("magnet:?{text}"), format!("magnet:?{hash}&{text}")] {
        if let Ok(magnet) = Magnet::parse(&link) {
            assert!(magnet.files.as_ref().is_none_or(|files| !files.is_empty() && files.len() <= 200_000));
            let _ = magnet.facts();
        }
    }
    let _ = lsd::parse(data, "cookie");
    let _ = upnp::service(text);
    let _ = upnp::location(data, IpAddr::from([192, 168, 1, 1]));
}

pub fn wire(data: &[u8]) {
    if let Some(bytes) = data.first_chunk::<HANDSHAKE>()
        && let Some(handshake) = Handshake::decode(bytes)
    {
        assert_eq!(Handshake::decode(&handshake.encode()), Some(handshake));
    }
    RUNTIME.block_on(async {
        let mut rest = data;
        while let Ok(message) = Message::read(&mut rest).await {
            if let Message::Extended(_, payload) = &message {
                let introduction = Introduction::decode(payload);
                if let Some(introduction) = introduction {
                    assert!(introduction.client.chars().count() <= 40);
                    let _ = introduction.encode();
                }
                let _ = Metadata::decode(payload);
                let peers = pex_peers(payload);
                assert!(compact(&peers).len() <= payload.len());
            }
            if message == Message::Other || matches!(message, Message::Piece { .. }) {
                continue;
            }
            let mut encoded = Vec::new();
            message.encode(&mut encoded);
            assert_eq!(Message::read(&mut &encoded[..]).await.expect("our own encoding is valid"), message);
        }
    });
}

/// Three small files in five pieces.
fn example() -> Arc<Metainfo> {
    static EXAMPLE: OnceLock<Arc<Metainfo>> = OnceLock::new();
    let create = || {
        let file = |length: i64, name: &'static str| {
            let path = Value::List(vec![name.into()]);
            Value::from(Dictionary::default().with("length", length).with("path", path))
        };
        let hashes = [b'h'; 100];
        let info = Dictionary::default()
            .with("name", "example")
            .with("piece length", 40_000)
            .with("pieces", &hashes[..])
            .with("files", Value::List(vec![file(50_000, "a"), file(1, "b"), file(120_000, "c")]))
            .encode();
        Arc::new(Metainfo::from_info(&info, Vec::new(), Vec::new()).expect("a valid example"))
    };
    EXAMPLE.get_or_init(create).clone()
}

fn place(resume: Option<Vec<u8>>, selected: Option<Vec<u32>>) -> TorrentPlace {
    let directory = std::env::temp_dir().join("ldm-fuzzing-writes-nothing-here");
    TorrentPlace { content: Arc::new([]), directory, name: "example".into(), selected, resume }
}

struct Host;

impl TorrentHost for Host {
    fn enter(&self, _: TorrentPhase) {}

    fn save(&self, _: Vec<u8>) -> io::Result<()> {
        Ok(())
    }

    fn rename(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
}

/// The part of a connection that comes after the greetings, with a torrent behind it.
pub fn conversation(data: &[u8]) {
    let meta = example();
    let (storage, _) = Storage::open(meta.clone(), &place(None, None), &Host).expect("nothing to read");
    let (link, _messages) =
        Link::new(1, ([127, 0, 0, 1], 1).into(), true, data.len().is_multiple_of(2), b"-XX0000-abcdefghijkl");
    link.owed.store(3, std::sync::atomic::Ordering::Relaxed);
    link.is_choked.store(data.len().is_multiple_of(3), std::sync::atomic::Ordering::Relaxed);
    let (events, mut received) = mpsc::channel(data.len() + 1);
    let conversation = Conversation {
        link,
        meta,
        storage: Arc::new(storage),
        traffic: Arc::new(TorrentTraffic::unlimited()),
        buffered: Arc::new(Semaphore::new(8)),
        events,
    };
    RUNTIME.block_on(async {
        // Ends with the data at the latest.
        assert!(conversation.listen(data).await.is_err());
        while received.try_recv().is_ok() {}
    });
}

/// Reads the data, and forgets what is written.
struct Tape<'a>(&'a [u8]);

impl AsyncRead for Tape<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(context, buffer)
    }
}

impl AsyncWrite for Tape<'_> {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

pub fn metadata(data: &[u8]) {
    RUNTIME.block_on(async {
        let share = resolve::Memory::new(64).share();
        let result = resolve::receive(&mut Tape(data), InfoHash([0; 20]), &share).await;
        assert!(result.is_err(), "nothing has this hash");
    });
}

pub fn tracker(data: &[u8]) {
    let _ = tracker::parse_answer(data);
    for is_v4 in [true, false] {
        if let Some(answer) = tracker::parse_udp_answer(data, is_v4) {
            assert!(answer.peers.len() <= data.len() / 6);
        }
    }
}

pub fn dht(data: &[u8]) {
    RUNTIME.block_on(dht::receive_anything(data));
}

/// Not from strangers, but a power failure can leave anything behind.
pub fn resume(data: &[u8]) {
    let meta = example();
    for selected in [None, Some(vec![1]), Some(vec![0, 2])] {
        let place = place(Some(data.to_vec()), selected);
        let state = State::load(&meta, &place);
        let encoded = state.encode();
        let again = State::load(&meta, &TorrentPlace { resume: Some(encoded.clone()), ..place.clone() });
        assert_eq!(again.encode(), encoded);
        let (insight, (stored, total)) = Storage::describe(&meta, &place);
        assert!(stored <= total && insight.map.len() == 256);
    }
}

#[cfg(test)]
mod tests {
    use std::panic::catch_unwind;
    use std::time::{Duration, Instant};

    use super::*;

    /// Inputs that get far, to begin with.
    pub fn seeds(target: &str) -> Vec<Vec<u8>> {
        let mut messages = Vec::new();
        for message in [
            Message::Bitfield(vec![0xf8]),
            Message::Have(3),
            Message::Request(crate::wire::Request { piece: 1, offset: 16384, length: 16384 }),
            Message::Reject(crate::wire::Request { piece: 1, offset: 16384, length: 16384 }),
            Message::Extended(
                0,
                b"d1:md11:ut_metadatai3e6:ut_pexi1ee13:metadata_sizei100e1:v3:abc4:reqqi250ee".to_vec(),
            ),
            Message::Extended(
                1,
                [&b"d8:msg_typei1e5:piecei0e10:total_sizei100ee"[..], &[b'x'; 100]].concat(),
            ),
            Message::Extended(2, b"d5:added6:123456e".to_vec()),
        ] {
            message.encode(&mut messages);
        }
        let piece = [&[0, 0, 0, 10, 7, 0, 0, 0, 1, 0, 0, 0, 0, 9][..], &messages].concat();
        let info = example().info.to_vec();
        let answer = b"d1:rd2:id20:abcdefghij01234567895:nodes26:abcdefghij0123456789\x7f\x00\x00\x01\x1a\xe15:token4:abcd6:valuesl6:123456ee1:t2:aa1:y1:re";
        let query = b"d1:ad2:id20:abcdefghij01234567899:info_hash20:mnopqrstuvwxyz1234564:porti6881e5:token8:abcdefghe1:q13:announce_peer1:t2:aa1:y1:qe";
        match target {
            "metainfo" | "bencode" => vec![wrap(&info, &["http://a.example/announce".into()]), info],
            "magnet" => vec![b"dn=a&tr=udp%3A%2F%2Ft%3A1&so=1,3-5&x.pe=1.2.3.4:5".to_vec()],
            "wire" | "conversation" | "metadata" => vec![messages, piece],
            "tracker" => vec![
                b"d8:intervali900e5:peers6:123456e".to_vec(),
                b"d5:peersld2:ip7:1.2.3.44:porti5eeee".to_vec(),
                vec![0; 24],
            ],
            "dht" => vec![answer.to_vec(), query.to_vec(), [&answer[..], &[0xff], query].concat()],
            _ => vec![State::load(&example(), &place(None, None)).encode()],
        }
    }

    fn mutate(input: &mut Vec<u8>, seeds: &[Vec<u8>]) {
        const TOKENS: [&[u8]; 8] =
            [b"e", b"i-1e", b"i4294967296e", b"99999999:", b"0:", b"l", b"d", b"\xff\xff\xff\xff"];
        let at = random_below(input.len() + 1);
        match random_below(6) {
            0 if at < input.len() => input[at] ^= 1 << random_below(8),
            1 if at < input.len() => input[at] = random_below(256) as u8,
            2 => input.truncate(at),
            3 => {
                let token = TOKENS[random_below(TOKENS.len())];
                input.splice(at..at, token.iter().copied());
            }
            4 => {
                let end = (at + random_below(20)).min(input.len());
                input.drain(at..end);
            }
            _ => {
                let other = &seeds[random_below(seeds.len())];
                input.extend(&other[random_below(other.len() + 1)..]);
            }
        }
    }

    use crate::random::below as random_below;

    #[test]
    fn nothing_that_strangers_send_ends_the_program() {
        for (name, target) in TARGETS {
            let seeds = seeds(name);
            seeds.iter().for_each(|seed| target(seed));
            let end = Instant::now() + Duration::from_millis(400);
            while Instant::now() < end {
                let mut input = seeds[random_below(seeds.len())].clone();
                (0..=random_below(5)).for_each(|_| mutate(&mut input, &seeds));
                let copy = input.clone();
                assert!(
                    catch_unwind(move || target(&copy)).is_ok(),
                    "{name}: {:?}",
                    input.escape_ascii().to_string()
                );
            }
        }
    }

    /// For `cargo fuzz`, see `fuzz/README.md`.
    #[test]
    #[ignore = "writes files"]
    fn write_seeds() {
        for (name, _) in TARGETS {
            let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus").join(name);
            std::fs::create_dir_all(&folder).unwrap();
            for (index, seed) in seeds(name).iter().enumerate() {
                std::fs::write(folder.join(format!("seed-{index}")), seed).unwrap();
            }
        }
    }
}
