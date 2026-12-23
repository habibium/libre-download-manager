//! Everything that reads what strangers send, for the fuzzer and for a short run with every test.
//!
//! The release profile aborts on a panic, so a single packet could end all downloads of the user.

use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, LazyLock, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use ldm_engine::{TorrentHost, TorrentPhase, TorrentPlace, TorrentTraffic};
use sha1::{Digest, Sha1};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::runtime::Runtime;
use tokio::sync::{Semaphore, mpsc};
use tokio::time::advance;

use crate::bencode::{self, Dictionary, Value};
use crate::bitfield::Bitfield;
use crate::metainfo::{BLOCK, InfoHash, Magnet, Metainfo, wrap};
use crate::peer::{Conversation, Link};
use crate::picker::{Block, PeerId};
use crate::storage::{Storage, layout, state::State, trial::Folder, trial::Trial};
use crate::swarm::stage::Stage;
use crate::wire::{HANDSHAKE, Handshake, Introduction, Message, Metadata, Request, compact, pex_peers};
use crate::{dht, lsd, resolve, tracker, upnp};

pub type Target = fn(&[u8]);

pub const TARGETS: [(&str, Target); 12] = [
    ("bencode", bencode),
    ("metainfo", metainfo),
    ("magnet", magnet),
    ("wire", wire),
    ("conversation", conversation),
    ("metadata", metadata),
    ("tracker", tracker),
    ("dht", dht),
    ("resume", resume),
    ("storage", storage),
    ("swarm", swarm),
    ("turns", turns),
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

/// Files that share pieces, with an empty one among them, and their content.
fn small_torrent() -> (Arc<Metainfo>, Vec<u8>) {
    static TORRENT: OnceLock<(Arc<Metainfo>, Vec<u8>)> = OnceLock::new();
    let create = || {
        let sizes = [("a", 50_000), ("b", 1), ("empty", 0), ("c", 120_000), ("d", 30_000)];
        let total: usize = sizes.iter().map(|(_, size)| size).sum();
        let content: Vec<u8> =
            (0..total as u32).map(|at| (at.wrapping_mul(0x9e37_79b1) >> 24) as u8).collect();
        let files = sizes.map(|(name, size)| {
            let path = Value::List(vec!["folder".into(), name.into()]);
            Value::from(Dictionary::default().with("length", size as i64).with("path", path))
        });
        let hashes: Vec<u8> = content.chunks(40_000).flat_map(Sha1::digest).collect();
        let info = Dictionary::default()
            .with("name", "small")
            .with("piece length", 40_000)
            .with("pieces", &hashes[..])
            .with("files", Value::List(files.into()))
            .encode();
        (Arc::new(Metainfo::from_info(&info, Vec::new(), Vec::new()).expect("a valid torrent")), content)
    };
    TORRENT.get_or_init(create).clone()
}

/// Two bytes for everything that happens to the files.
pub fn storage(data: &[u8]) {
    let (meta, content) = small_torrent();
    let mut trial = Trial::new(meta, content);
    data.as_chunks::<2>().0.iter().take(60).for_each(|step| trial.step(step[0], step[1]));
    trial.finish();
}

/// Three bytes for everything that one of several users does. Whatever it is, somebody honest who
/// comes afterwards must be able to send all of it.
pub fn swarm(data: &[u8]) {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build();
    runtime.expect("a runtime").block_on(async {
        let (meta, content) = small_torrent();
        let folder = Folder::new();
        let mut stage = Stage::new(meta.clone(), &folder.0);
        let mut users: Vec<PeerId> = Vec::new();
        let block_of = |piece: u8, index: u8| {
            let piece = u32::from(piece) % meta.pieces();
            Block { piece, index: u32::from(index) % meta.blocks(piece) }
        };
        let content_of = |block: Block| {
            let start = meta.piece_start(block.piece) as usize + block.offset() as usize;
            content[start..][..meta.block_size(block.piece, block.index) as usize].to_vec()
        };
        for &[action, who, what] in data.as_chunks::<3>().0.iter().take(400) {
            if action < 40 && users.len() < 40 {
                let door = (what % 4 == 0).then(|| ([9, 9, 9, who % 4], u16::from(what) + 1).into());
                users.extend(stage.join(who % 2 == 0, door));
            }
            if action >= 230 {
                match action % 4 {
                    0 => stage.select((0..5).filter(|file| what & (1 << file) != 0).collect()),
                    1 => stage.work_of_the_disk(),
                    _ => {
                        advance(Duration::from_secs(u64::from(what % 45))).await;
                        stage.tick();
                    }
                }
                stage.follow_up();
                continue;
            }
            let Some(&id) = users.get(usize::from(who) % users.len().max(1)) else { continue };
            let block = block_of(what, what >> 4);
            let request = Request { piece: block.piece, offset: block.offset(), length: 1 };
            match action % 20 {
                0 => stage.says(id, Message::Choke),
                1 | 2 => stage.says(id, Message::Unchoke),
                3 => stage.says(id, Message::Interested),
                4 => stage.says(id, Message::NotInterested),
                5 => stage.says(id, Message::Have(u32::from(what))),
                6 => stage.says(id, Message::Bitfield(vec![what])),
                7 | 8 => stage.says(id, Message::HaveAll),
                9 => stage.says(id, Message::HaveNone),
                10 => stage.says(id, Message::Reject(request)),
                11 => stage.says(id, Message::Port(u16::from(what))),
                12 => stage.leaves(id),
                13 => stage.stop_listening(id),
                14 => stage.delivers(id, block, content_of(block)),
                15 => stage.follow_up(),
                lies => {
                    if let Some(&block) = stage.asked(id).get(usize::from(what) % 8) {
                        let mut data = content_of(block);
                        data[0] ^= u8::from(lies > 17);
                        stage.delivers(id, block, data);
                    }
                }
            }
        }
        stage.select((0..5).collect());
        stage.work_of_the_disk();
        stage.follow_up();
        let honest = stage.join(true, None).expect("room for one more");
        stage.says(honest, Message::HaveAll);
        stage.says(honest, Message::Unchoke);
        stage.follow_up();
        // The others are silent from now on, and everybody may have a turn first.
        for _ in 0..20_000 {
            while let Some(&block) = stage.asked(honest).first() {
                stage.delivers(honest, block, content_of(block));
                stage.work_of_the_disk();
                stage.follow_up();
            }
            if stage.is_complete() {
                return;
            }
            advance(Duration::from_secs(1)).await;
            stage.tick();
        }
        assert!(!stage.is_there(honest), "somebody honest was not asked");
        panic!("somebody honest was let go");
    });
}

/// What somebody does who has everything and seems to be willing to send it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Manner {
    Honest,
    /// Honest as well, but sends nothing for half a minute after every minute.
    Moody,
    Silent,
    /// Sends everything but the last block of a piece.
    Unfinished,
    /// One block of every piece is wrong.
    Liar,
    /// As well, and never sends the last one. Refuses it, so that others may take over.
    CleverLiar,
    /// Sends what is right, but is gone every now and then.
    Restless,
}

const MANNERS: [Manner; 7] = [
    Manner::Honest,
    Manner::Moody,
    Manner::Silent,
    Manner::Unfinished,
    Manner::Liar,
    Manner::CleverLiar,
    Manner::Restless,
];

struct User {
    id: PeerId,
    is_fast: bool,
    manner: Manner,
    /// Seconds that the line needs for a block.
    pace: u64,
    /// Is sent to its end, whatever happens in the meantime.
    under_way: Option<(Block, u64)>,
}

impl User {
    fn come(stage: &mut Stage, is_fast: bool, manner: Manner, pace: u64) -> Self {
        let id = stage.join(is_fast, None).expect("room for a few");
        let pieces = stage.swarm.pieces();
        stage.says(id, Message::Bitfield(Bitfield::full(pieces).as_bytes().to_vec()));
        stage.says(id, Message::Unchoke);
        stage.follow_up();
        Self { id, is_fast, manner, pace, under_way: None }
    }

    /// What happens in one second.
    fn act(&mut self, stage: &mut Stage, second: u64, (meta, content): (&Metainfo, &[u8])) {
        if self.manner == Manner::Restless && second % (self.pace * 5) == self.id % 20 {
            stage.leaves(self.id);
            stage.follow_up();
        }
        if !stage.is_there(self.id) {
            // Comes back as somebody else, also after having been found out.
            assert!(!matches!(self.manner, Manner::Honest | Manner::Moody), "somebody honest was let go");
            *self = Self::come(stage, self.is_fast, self.manner, self.pace);
        }
        let is_last = |block: Block| block.index + 1 == meta.blocks(block.piece) && block.index > 0;
        if let Some((block, _)) = self.under_way.filter(|(_, end)| second >= *end) {
            self.under_way = None;
            let start = meta.piece_start(block.piece) as usize + block.offset() as usize;
            let mut data = content[start..][..meta.block_size(block.piece, block.index) as usize].to_vec();
            let is_liar = matches!(self.manner, Manner::Liar | Manner::CleverLiar);
            data[0] ^= u8::from(is_liar && block.index == 0);
            stage.delivers(self.id, block, data);
            stage.work_of_the_disk();
            stage.follow_up();
        }
        let is_in_the_mood = self.manner != Manner::Moody || second % 90 < 60;
        if self.manner == Manner::Moody && second % 90 == 60 {
            self.refuse(stage, |_| true);
        } else if self.manner == Manner::Moody && second.is_multiple_of(90) {
            stage.says(self.id, Message::Unchoke);
            stage.follow_up();
        }
        let asked = stage.asked(self.id);
        if self.manner == Manner::CleverLiar && !asked.is_empty() && asked.iter().all(|block| is_last(*block))
        {
            self.refuse(stage, |_| true);
            stage.says(self.id, Message::Unchoke);
            stage.follow_up();
        }
        let would_send = |block: &Block| match self.manner {
            Manner::Silent => false,
            Manner::Unfinished | Manner::CleverLiar => !is_last(*block),
            _ => is_in_the_mood,
        };
        if self.under_way.is_none()
            && let Some(block) = asked.into_iter().find(would_send)
        {
            self.under_way = Some((block, second + self.pace));
        }
    }

    fn refuse(&self, stage: &mut Stage, is_meant: impl Fn(&Block) -> bool) {
        let asked = stage.asked(self.id);
        stage.says(self.id, Message::Choke);
        for block in asked.into_iter().filter(|block| self.is_fast && is_meant(block)) {
            let length = stage.swarm.block_size(block);
            stage.says(
                self.id,
                Message::Reject(Request { piece: block.piece, offset: block.offset(), length }),
            );
        }
        stage.follow_up();
    }
}

/// One byte for somebody honest with a slow line, and two for everybody else. All pieces were wrong
/// once. They have to be right after a while, and after a few turns of the honest user.
pub fn turns(data: &[u8]) {
    let Some((&first, others)) = data.split_first() else { return };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build();
    runtime.expect("a runtime").block_on(async {
        let (meta, content) = small_torrent();
        let folder = Folder::new();
        let mut stage = Stage::new(meta.clone(), &folder.0);
        // From 16 KB down to half of one per second.
        let pace = |byte: u8| u64::from(byte / 7) + 1;
        while (stage.swarm.wrong_pieces().len() as u32) < meta.pieces() {
            let spoiler = User::come(&mut stage, false, Manner::Liar, 0);
            while stage.is_there(spoiler.id) {
                let known = stage.swarm.wrong_pieces();
                let asked = stage.asked(spoiler.id);
                let block = asked.into_iter().find(|block| !known.contains(&block.piece));
                let block = block.expect("one that nobody has sent yet");
                stage.delivers(
                    spoiler.id,
                    block,
                    vec![0; meta.block_size(block.piece, block.index) as usize],
                );
                stage.work_of_the_disk();
                stage.follow_up();
            }
        }
        let mut users: Vec<User> = Vec::new();
        for &[manner, speed] in others.as_chunks::<2>().0.iter().take(7) {
            let manner_of = MANNERS[usize::from(manner / 2) % MANNERS.len()];
            users.push(User::come(&mut stage, manner % 2 == 0, manner_of, pace(speed)));
        }
        let manner = if first % 7 == 0 { Manner::Moody } else { Manner::Honest };
        let honest = User::come(&mut stage, first % 2 == 0, manner, pace(first));
        let id = honest.id;
        users.push(honest);
        for second in 1..200_000 {
            for user in &mut users {
                user.act(&mut stage, second, (&meta, &content));
            }
            let turns = stage.swarm.turns_of(id);
            assert!(turns <= 8, "{turns} turns were not enough for the same user");
            if stage.is_complete() {
                return;
            }
            advance(Duration::from_secs(1)).await;
            stage.tick();
        }
        panic!("somebody honest was there all the time");
    });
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
    use std::time::Instant;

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
            "storage" => vec![
                [0, 0, 0, 1, 0, 2, 8, 0, 6, 3, 6, 31, 11, 0, 0, 3, 10, 0].to_vec(),
                [0, 0, 0, 1, 8, 0, 12, 0, 13, 0, 0, 2, 14, 4, 11, 0].to_vec(),
                [0, 3, 0, 4, 9, 0, 15, 13, 0, 1, 14, 2, 10, 0, 15, 1].to_vec(),
                [1, 0, 0, 1, 8, 0, 13, 0, 11, 2, 0, 211, 14, 122, 0, 4, 11, 0].to_vec(),
            ],
            "swarm" => vec![
                [[1, 0, 1], [47, 0, 0], [41, 0, 0], [1, 1, 1], [47, 1, 0], [41, 1, 0]].concat(),
                [[1, 0, 1], [47, 0, 0], [41, 0, 0], [58, 0, 0], [58, 0, 1], [231, 0, 44], [233, 0, 0]]
                    .concat(),
                [[2, 1, 1], [47, 0, 0], [41, 0, 0], [53, 0, 0], [52, 0, 0], [232, 0, 5], [230, 0, 31]]
                    .concat(),
            ],
            "turns" => vec![
                vec![255, 4, 0],
                vec![100, 6, 50, 8, 10, 10, 0, 12, 30],
                vec![133, 2, 255, 0, 200, 11, 1, 4, 0, 5, 0],
                vec![203, 67, 127],
                vec![168, 33, 252, 32, 132, 138, 56, 5, 217],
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
