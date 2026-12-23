//! A torrent without connections. Whoever uses it plays all other users, and the disk.

use std::io;
use std::path::Path;

use ldm_engine::{HttpTransport, TorrentNetwork, TorrentPlace, TorrentSettings};
use tokio::sync::Semaphore;

use super::*;
use crate::Options;
use crate::storage::Written;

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

impl Swarm {
    pub fn pieces(&self) -> u32 {
        self.meta.pieces()
    }

    pub fn block_size(&self, block: Block) -> u32 {
        self.meta.block_size(block.piece, block.index)
    }

    pub fn wrong_pieces(&self) -> BTreeSet<u32> {
        self.picker.suspicious().clone()
    }

    /// How often somebody has begun to send the same wrong piece.
    pub fn turns_of(&self, id: PeerId) -> u32 {
        self.picker.turns_of(id)
    }
}

pub struct Stage {
    pub swarm: Swarm,
    jobs: mpsc::UnboundedReceiver<Job>,
    /// What was sent to somebody and not read yet. Without an entry, they do not listen.
    outputs: HashMap<PeerId, mpsc::Receiver<Vec<u8>>>,
    permits: Arc<Semaphore>,
    count: u32,
    _channels: Channels,
}

impl Stage {
    pub fn new(meta: Arc<Metainfo>, folder: &Path) -> Self {
        let place = TorrentPlace {
            content: Arc::new([]),
            directory: folder.to_owned(),
            name: "stage".into(),
            selected: None,
            resume: None,
        };
        let settings = watch::channel(TorrentSettings::default()).1;
        let network =
            TorrentNetwork { transport: Arc::new(HttpTransport::new()), settings, cache: folder.to_owned() };
        let options = Options { bootstrap: Arc::new([]), local_discovery: false };
        let job = TorrentJob {
            place,
            peers: Vec::new(),
            only_seed: false,
            uploaded: 0,
            host: Arc::new(Host),
            traffic: Arc::new(TorrentTraffic::unlimited()),
            network: network.clone(),
            stop: watch::channel(false).1,
        };
        let running = Running::new(meta.clone(), &job);
        let (storage, _) = Storage::open(meta.clone(), &job.place, &Host).expect("an empty folder");
        let (disk, jobs) = Disk::idle();
        let disk = (disk, mpsc::unbounded_channel().1);
        let network = Network::start(Arc::new(options), network);
        let (swarm, channels) = Swarm::start(meta, Arc::new(storage), running, network, &job, disk);
        Self {
            swarm,
            jobs,
            outputs: HashMap::new(),
            permits: Arc::new(Semaphore::new(Semaphore::MAX_PERMITS)),
            count: 0,
            _channels: channels,
        }
    }

    /// Somebody calls us from an address of their own, or answers if they have a `door`.
    pub fn join(&mut self, is_fast: bool, door: Option<SocketAddr>) -> Option<PeerId> {
        self.count += 1;
        let [_, a, b, c] = self.count.to_be_bytes();
        let address = door.unwrap_or(([8, a, b, c], 6881).into());
        let mut peer_id = *b"-XX0000-________________".first_chunk::<20>().expect("long enough");
        peer_id[16..].copy_from_slice(&self.count.to_be_bytes());
        let info_hash = self.swarm.meta.info_hash;
        let handshake = Handshake { info_hash, peer_id, has_extensions: true, is_fast, has_dht: false };
        let (link, output) = self.swarm.admit(address, &handshake, door.is_none())?;
        self.outputs.insert(link.id, output);
        Some(link.id)
    }

    /// Reads nothing any more, as if the connection had just broken.
    pub fn stop_listening(&mut self, id: PeerId) {
        self.outputs.remove(&id);
    }

    pub fn is_there(&self, id: PeerId) -> bool {
        self.swarm.peers.contains_key(&id)
    }

    pub fn says(&mut self, id: PeerId, message: Message) {
        self.swarm.hear(id, Event::Message(message));
    }

    pub fn leaves(&mut self, id: PeerId) {
        self.swarm.hear(id, Event::Gone);
    }

    pub fn follow_up(&mut self) {
        self.swarm.follow_up();
        self.check();
    }

    pub fn tick(&mut self) {
        self.swarm.tick();
        self.follow_up();
    }

    /// Blocks that they are asked for right now.
    pub fn asked(&self, id: PeerId) -> Vec<Block> {
        let mut asked: Vec<Block> =
            self.swarm.peers.get(&id).into_iter().flat_map(|peer| &peer.asked).copied().collect();
        asked.sort_unstable();
        asked
    }

    pub fn delivers(&mut self, id: PeerId, block: Block, data: Vec<u8>) {
        let permit = self.permits.clone().try_acquire_owned().expect("nobody closes it");
        if let Some(peer) = self.swarm.peers.get(&id) {
            peer.link.received.fetch_add(data.len() as u64, Ordering::Relaxed);
        }
        self.swarm.hear(id, Event::Data { block, data, permit });
    }

    pub fn work_of_the_disk(&mut self) {
        while let Ok(job) = self.jobs.try_recv() {
            match job {
                Job::Write { block: Block { piece, index }, data, .. } => {
                    let written =
                        self.swarm.storage.write_block(piece, index, &data).expect("a disk that works");
                    if written == Written::Spoiled {
                        self.swarm.start_over();
                    } else if written != Written::More {
                        let digests = self.swarm.storage.digests(piece).expect("was just written");
                        self.swarm.judge(piece, written == Written::Good, digests);
                    }
                }
                Job::Drop(piece) => self.swarm.storage.drop_unfinished(piece),
                Job::Select(files) => {
                    self.swarm.storage.select(&files, &Host).expect("a disk that works");
                    self.swarm.start_over();
                }
            }
        }
    }

    pub fn select(&mut self, files: Vec<u32>) {
        self.swarm.disk.send(Job::Select(files));
    }

    pub fn is_complete(&self) -> bool {
        self.swarm.storage.wanted().count() == 0
    }

    /// What has to be true at any time, whatever others do.
    fn check(&mut self) {
        assert!(self.swarm.peers.len() <= MAX_PEERS);
        assert!(self.swarm.leaving.is_empty() && self.swarm.released.is_empty());
        for peer in self.swarm.peers.values() {
            assert!(peer.asked.len() <= MAX_WINDOW as usize);
            assert!(peer.fuss <= MAX_FUSS);
        }
        let peers = &self.swarm.peers;
        self.outputs.retain(|id, output| {
            while output.try_recv().is_ok() {}
            peers.contains_key(id)
        });
    }
}

#[cfg(test)]
mod tests {
    use ldm_testserver::Content;
    use ldm_testserver::torrent::TestTorrent;
    use tempfile::TempDir;
    use tokio::time::advance;

    use super::*;

    struct Play {
        stage: Stage,
        torrent: TestTorrent,
        _folder: TempDir,
    }

    const KB: u64 = 1024;

    /// Pieces of four blocks each.
    fn play(pieces: u64) -> Play {
        let torrent = TestTorrent::file("a.bin", Content::new(1, pieces * 64 * KB));
        let folder = tempfile::tempdir().unwrap();
        let meta = Arc::new(Metainfo::parse(&torrent.content()).unwrap());
        Play { stage: Stage::new(meta, folder.path()), torrent, _folder: folder }
    }

    impl Play {
        /// Has all pieces and is ready to send them.
        fn helper(&mut self, is_fast: bool) -> PeerId {
            let id = self.stage.join(is_fast, None).unwrap();
            let all = Bitfield::full(self.stage.swarm.meta.pieces());
            self.stage.says(id, Message::Bitfield(all.as_bytes().to_vec()));
            self.stage.says(id, Message::Unchoke);
            self.stage.follow_up();
            id
        }

        fn delivers(&mut self, id: PeerId, block: Block, is_right: bool) {
            let piece = self.torrent.piece(block.piece);
            let mut data = piece.chunks(BLOCK as usize).nth(block.index as usize).unwrap().to_vec();
            data[0] ^= u8::from(!is_right);
            self.stage.delivers(id, block, data);
        }

        /// Sends everything they are asked for, until there is nothing more.
        fn works(&mut self, id: PeerId) {
            while let Some(&block) = self.stage.asked(id).first() {
                self.delivers(id, block, true);
                self.stage.work_of_the_disk();
                self.stage.follow_up();
            }
        }

        fn sends(&mut self, id: PeerId, block: Block, is_right: bool) {
            self.delivers(id, block, is_right);
            self.stage.work_of_the_disk();
            self.stage.follow_up();
        }

        /// The only piece was wrong before.
        fn spoil(&mut self) {
            let liar = self.helper(true);
            for block in self.stage.asked(liar) {
                self.sends(liar, block, block.index > 0);
            }
            assert!(!self.stage.is_there(liar));
        }

        async fn seconds(&mut self, seconds: u32) {
            for _ in 0..seconds {
                advance(Duration::from_secs(1)).await;
                self.stage.tick();
            }
        }

        fn is_complete(&self) -> bool {
            self.stage.swarm.have.is_full()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn everybody_may_leave_at_the_same_moment() {
        for is_fast in [false, true] {
            // More users than blocks, so most of them wait for something to do.
            let mut play = play(2);
            let ids: Vec<PeerId> = (0..60).map(|_| play.helper(is_fast)).collect();
            let idle = ids.iter().filter(|id| play.stage.asked(**id).is_empty()).count();
            assert!((30..60).contains(&idle));
            ids.iter().for_each(|id| play.stage.stop_listening(*id));
            play.stage.leaves(ids[0]);
            play.stage.leaves(ids[1]);
            play.stage.follow_up();
            play.seconds(40).await;
            assert!(play.stage.swarm.peers.is_empty());
            let helper = play.helper(true);
            play.works(helper);
            assert!(play.is_complete());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn silent_users_do_not_keep_the_last_block() {
        let mut play = play(1);
        let silent = [play.helper(false), play.helper(true), play.helper(true)];
        assert!(silent.iter().all(|id| play.stage.asked(*id).len() == 4));
        let late = play.helper(true);
        assert!(play.stage.asked(late).is_empty());
        play.seconds(11).await;
        play.works(late);
        assert!(play.is_complete());
    }

    #[tokio::test(start_paused = true)]
    async fn users_who_were_silent_before_do_not_keep_the_last_block() {
        let mut play = play(1);
        (0..3).for_each(|_| {
            play.helper(false);
        });
        play.seconds(36).await;
        let late = play.helper(true);
        play.seconds(11).await;
        play.works(late);
        assert!(play.is_complete());
    }

    #[tokio::test(start_paused = true)]
    async fn a_wrong_block_and_many_silent_users_do_not_lock_a_piece() {
        let mut play = play(2);
        let liar = play.helper(false);
        let wrong = play.stage.asked(liar)[0];
        play.delivers(liar, wrong, false);
        let silent: Vec<PeerId> = (0..10).map(|_| play.helper(false)).collect();
        let honest = play.helper(true);
        play.seconds(31).await;
        let mut waited = 0;
        while !play.is_complete() {
            play.works(honest);
            play.seconds(1).await;
            waited += 1;
            assert!(waited < 30, "still {:?}", play.stage.swarm.wanted.ones().collect::<Vec<_>>());
        }
        assert!(!play.stage.is_there(liar) && play.stage.is_there(silent[0]));
    }

    #[tokio::test(start_paused = true)]
    async fn somebody_who_was_good_before_does_not_keep_a_wrong_piece_in_silence() {
        for is_fast in [false, true] {
            let mut play = play(2);
            let silent = play.helper(is_fast);
            for block in play.stage.asked(silent).into_iter().take(5) {
                play.sends(silent, block, block.piece == 0);
            }
            let honest = play.helper(is_fast);
            play.stage.says(silent, Message::Choke);
            play.stage.follow_up();
            play.works(honest);
            play.stage.says(silent, Message::Unchoke);
            play.stage.follow_up();
            for _ in 0..60 {
                play.works(honest);
                play.seconds(1).await;
            }
            assert!(play.is_complete());
        }
    }

    /// Those who send what is under way to its end, one block after the other.
    #[tokio::test(start_paused = true)]
    async fn slow_users_send_a_wrong_piece_again() {
        for (count, pace) in [(1, 33), (2, 4), (2, 8), (2, 11), (2, 14), (2, 33), (5, 33)] {
            let mut play = play(1);
            play.spoil();
            let users: Vec<PeerId> = (0..count).map(|_| play.helper(true)).collect();
            let mut under_way = vec![None; count];
            let (mut seconds, mut sent) = (0, 0);
            while !play.is_complete() {
                for (&id, under_way) in users.iter().zip(&mut under_way) {
                    if let Some((block, _)) = under_way.filter(|(_, end)| seconds >= *end) {
                        (*under_way, sent) = (None, sent + 1);
                        play.sends(id, block, true);
                    }
                    let next = play.stage.asked(id).first().copied();
                    *under_way = under_way.or(next.map(|block| (block, seconds + pace)));
                }
                play.seconds(1).await;
                seconds += 1;
                assert!(seconds < 1000, "one block every {pace} seconds from each of {count}");
            }
            assert!(sent <= 4 + 4 * count, "{sent} blocks instead of 4 from {count}");
        }
    }

    /// What somebody is in the middle of cannot be taken back, and would come twice.
    #[tokio::test(start_paused = true)]
    async fn slow_users_are_not_asked_again_at_once() {
        let mut play = play(1);
        let slow = play.helper(true);
        let first = play.stage.asked(slow)[0];
        play.seconds(33).await;
        assert!(play.stage.asked(slow).is_empty());
        play.sends(slow, first, true);
        let next = play.stage.asked(slow);
        assert!(!next.is_empty() && !next.contains(&first));
        // But nobody is forgotten.
        play.seconds(45).await;
        assert!(!play.stage.asked(slow).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn our_own_limit_does_not_cost_anybody_the_turn() {
        let mut play = play(1);
        play.spoil();
        let users = [play.helper(true), play.helper(true)];
        let holder = users.into_iter().find(|id| !play.stage.asked(*id).is_empty()).unwrap();
        for _ in 0..4 {
            let block = play.stage.asked(holder)[0];
            play.stage.swarm.peers[&holder].link.is_waiting.store(true, Ordering::Relaxed);
            play.seconds(50).await;
            play.sends(holder, block, true);
        }
        assert!(play.is_complete());
    }

    /// Everybody who sends a part of the same attempt would look guilty, so nobody could be banned.
    #[tokio::test(start_paused = true)]
    async fn a_liar_who_leaves_the_last_block_to_others_is_found_out() {
        let mut play = play(1);
        play.spoil();
        let (liar, honest) = (play.helper(false), play.helper(false));
        let (mut lies, mut seconds) = (0, 0);
        while !play.is_complete() {
            for block in play.stage.asked(liar).into_iter().filter(|block| block.index != 3) {
                play.sends(liar, block, block.index != 0);
                lies += 1;
            }
            if play.stage.is_there(liar) {
                play.stage.says(liar, Message::Choke);
                play.stage.follow_up();
                play.stage.says(liar, Message::Unchoke);
                play.stage.follow_up();
            }
            play.works(honest);
            play.seconds(1).await;
            seconds += 1;
            assert!(seconds < 60);
        }
        assert!(lies <= 6 && play.stage.is_there(honest));
        assert_eq!(play.stage.is_there(liar), lies == 0, "nobody is let go for nothing");
    }

    /// Whoever completes what a liar has begun must not be blamed for it.
    #[tokio::test(start_paused = true)]
    async fn only_liars_are_banned() {
        let doors: Vec<SocketAddr> = (1..=3).map(|port| ([8, 8, 8, 8], port).into()).collect();
        let full = Bitfield::full(12).as_bytes().to_vec();
        // Whoever comes first gets the first block of a piece.
        for liar in 0..3 {
            let mut play = play(12);
            let users = [0, 1, 2].map(|index| {
                let id = play.stage.join(true, Some(doors[index])).unwrap();
                play.stage.says(id, Message::Bitfield(full.clone()));
                play.stage.says(id, Message::Unchoke);
                play.stage.follow_up();
                id
            });
            let mut rounds = 0;
            while !play.is_complete() {
                for (index, id) in users.into_iter().enumerate() {
                    if let Some(&block) = play.stage.asked(id).first() {
                        play.delivers(id, block, index != liar);
                    }
                }
                play.stage.work_of_the_disk();
                play.stage.follow_up();
                play.seconds(1).await;
                rounds += 1;
                assert!(rounds < 500);
            }
            let swarm = &play.stage.swarm;
            for (index, &door) in doors.iter().enumerate() {
                assert_eq!(swarm.is_banned(door, false), index == liar);
                assert!(swarm.is_banned(door, true), "whoever calls us from there may be the liar");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_pays_for_what_was_there_before() {
        let mut play = play(8);
        let liar = play.helper(true);
        for piece in 0..8 {
            play.delivers(liar, Block { piece, index: 0 }, false);
        }
        play.stage.work_of_the_disk();
        play.stage.leaves(liar);
        // As after the next start.
        play.stage.swarm.start_over();
        play.stage.follow_up();
        let honest = play.helper(true);
        for _ in 0..20 {
            play.works(honest);
            play.seconds(1).await;
        }
        assert!(play.is_complete() && play.stage.swarm.banned.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn expensive_messages_have_an_end() {
        for (message, most) in [
            (Message::HaveAll, 5),
            (Message::HaveNone, 5),
            (Message::Bitfield(vec![0]), 5),
            (Message::Port(1), 5),
            (Message::Choke, 100),
        ] {
            let mut play = play(8);
            let id = play.stage.join(true, None).unwrap();
            let mut count = 0;
            while play.stage.is_there(id) && count < 1000 {
                play.stage.says(id, message.clone());
                play.stage.follow_up();
                count += 1;
            }
            assert_eq!(count, most + 1, "{message:?}");
        }
        // As somebody with little to do may.
        let mut play = play(8);
        let id = play.helper(true);
        for round in 0..200 {
            play.stage.says(id, if round % 2 == 0 { Message::Choke } else { Message::Unchoke });
            play.seconds(1).await;
        }
        assert!(play.stage.is_there(id));
    }
}
