//! Everything that may happen to the files of a torrent, in any order: crashes, other choices, and a
//! user who moves, edits and deletes them.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use ldm_engine::TorrentPhase;

use super::*;

#[derive(Default)]
struct Host {
    resume: Mutex<Option<Vec<u8>>>,
    is_full: AtomicBool,
}

impl TorrentHost for Host {
    fn enter(&self, _: TorrentPhase) {}

    fn save(&self, resume: Vec<u8>) -> io::Result<()> {
        if self.is_full.swap(false, Ordering::Relaxed) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        *self.resume.lock().unwrap() = Some(resume);
        Ok(())
    }

    fn rename(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
}

/// Deleted when dropped.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("ldm-trial-{}-{count}", std::process::id()));
        fs::create_dir_all(&path).expect("a place for temporary files");
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct Trial {
    meta: Arc<Metainfo>,
    content: Vec<u8>,
    folder: Folder,
    host: Host,
    storage: Storage,
    selected: Vec<u32>,
    /// What the user has made of files, by name.
    mine: HashMap<PathBuf, Vec<u8>>,
    /// Those that were replaced by a copy. They may stay if nothing proves what they are.
    copies: HashSet<PathBuf>,
    clock: SystemTime,
}

impl Trial {
    pub fn new(meta: Arc<Metainfo>, content: Vec<u8>) -> Self {
        let (folder, host) = (Folder::new(), Host::default());
        let selected: Vec<u32> = (0..meta.files.len() as u32).collect();
        let place = place(&folder, &selected, &host);
        let (storage, _) = Storage::open(meta.clone(), &place, &host).expect("an empty folder");
        storage.save(&host).expect("an empty folder");
        let (mine, copies, clock) = (HashMap::new(), HashSet::new(), SystemTime::now());
        Self { meta, content, folder, host, storage, selected, mine, copies, clock }
    }

    pub fn step(&mut self, action: u8, choice: u8) {
        let result = match action % 16 {
            0..=3 => self.fetch(choice, true),
            4 => self.fetch(choice, false),
            5 => self.write(choice, 0, true),
            6 | 7 => {
                let files = self.meta.files.len() as u32;
                self.selected = (0..files).filter(|file| choice & (1 << file) != 0).collect();
                self.storage.select(&self.selected, &self.host)
            }
            8 => self.storage.save(&self.host),
            9 => {
                self.host.is_full.store(true, Ordering::Relaxed);
                let result = self.storage.save(&self.host);
                self.host.is_full.store(false, Ordering::Relaxed);
                result
            }
            10 => self.storage.close_all(&self.host, true).map(|()| self.start_again()),
            _ => {
                match action % 16 {
                    // Killed.
                    11 => self.start_again(),
                    12 => self.storage.handles.lock().unwrap().clear(),
                    13 => self.take_away(choice),
                    14 => self.edit(choice),
                    _ => self.replace(choice),
                }
                Ok(())
            }
        };
        if result.is_err() {
            // As after every error: the torrent has failed, and somebody tries again.
            let _ = self.storage.close_all(&self.host, false);
            self.start_again();
        }
        self.check();
    }

    fn start_again(&mut self) {
        let place = place(&self.folder, &self.selected, &self.host);
        let (storage, doubts) =
            Storage::open(self.meta.clone(), &place, &self.host).expect("the folder is there");
        for piece in doubts {
            storage.check(piece).expect("the files can be read");
        }
        storage.accept();
        for piece in storage.have().ones() {
            assert!(
                storage.is_right(piece).is_ok_and(|is_right| is_right),
                "piece {piece} is not what it claims to be"
            );
        }
        storage.save(&self.host).expect("nothing is in the way");
        self.storage = storage;
    }

    fn write(&self, piece: u8, block: u32, is_right: bool) -> io::Result<()> {
        let piece = u32::from(piece) % self.meta.pieces();
        let start = self.meta.piece_start(piece) as usize + (block * BLOCK) as usize;
        let mut data = self.content[start..][..self.meta.block_size(piece, block) as usize].to_vec();
        data[0] ^= u8::from(!is_right);
        let written = self.storage.write_block(piece, block, &data)?;
        assert!(is_right || written != Written::Good, "wrong data was taken for right");
        if written == Written::Spoiled { self.storage.save(&self.host) } else { Ok(()) }
    }

    fn fetch(&self, piece: u8, is_right: bool) -> io::Result<()> {
        let blocks = self.meta.blocks(u32::from(piece) % self.meta.pieces());
        (0..blocks).try_for_each(|block| self.write(piece, block, is_right))
    }

    fn file(&self, choice: u8) -> (usize, PathBuf, PathBuf) {
        let index = usize::from(choice >> 2) % self.meta.files.len();
        let state = self.storage.lock();
        let path = |name: &str| self.storage.root.join(name);
        (index, path(&state.files[index].part), path(&state.files[index].name))
    }

    fn take_away(&mut self, choice: u8) {
        let (_, part, target) = self.file(choice);
        match choice % 4 {
            0 => {
                let _ = fs::remove_dir_all(&self.storage.root);
                self.mine.clear();
            }
            1 => {
                let _ = fs::remove_file(self.storage.root.join(SPILL));
            }
            2 => {
                self.mine.remove(&part);
                let _ = fs::remove_file(part);
            }
            _ => {
                // Once it is fetched again, the name of the partial file is ours.
                if self.mine.remove(&part).is_some() {
                    let _ = fs::remove_file(part);
                }
                self.mine.remove(&target);
                let _ = fs::remove_file(target);
            }
        }
    }

    /// Whatever has a final name may be edited, and a name that is still free may be taken.
    fn edit(&mut self, choice: u8) {
        let (index, _, target) = self.file(choice);
        let mut content = fs::read(&target).unwrap_or_default();
        match choice % 4 {
            0 => content.extend(b"mine"),
            1 => content.truncate(content.len() / 2),
            _ if !content.is_empty() => {
                let at = content.len() - 1;
                content[at] ^= 0xff;
            }
            _ => content.push(1),
        }
        let file = &self.meta.files[index];
        let is_right = content == self.content[file.start as usize..file.end() as usize];
        if !self.put(&target, &content) {
            return;
        }
        if is_right {
            self.mine.remove(&target);
            self.copies.insert(target);
        } else {
            self.mine.insert(target, content);
        }
    }

    /// By a copy with the same content, or a partial file by an older one.
    fn replace(&mut self, choice: u8) {
        let (index, part, target) = self.file(choice);
        let saved = State::load(&self.meta, &place(&self.folder, &self.selected, &self.host));
        let is_done = saved.files[index].status == Status::Done;
        let path = if choice.is_multiple_of(2) { &target } else { &part };
        if let Ok(content) = fs::read(path) {
            let _ = fs::remove_file(path);
            self.put(path, &content);
            self.copies.insert(path.clone());
        } else if is_done && target.exists() && !choice.is_multiple_of(2) {
            // A finished file has no partial one, so this belongs to somebody else.
            self.put(&part, b"of another program");
            self.mine.insert(part, b"of another program".to_vec());
        }
    }

    fn put(&mut self, path: &Path, content: &[u8]) -> bool {
        let is_written = path.parent().is_some_and(|folder| fs::create_dir_all(folder).is_ok())
            && fs::write(path, content).is_ok();
        // People are slower than the clock of a file system.
        self.clock += Duration::from_secs(1);
        if let Ok(file) = File::options().write(true).open(path) {
            let _ = file.set_modified(self.clock);
        }
        is_written
    }

    /// Finished files are right, and nobody but the user touches what is theirs.
    fn check(&self) {
        let state = self.storage.lock();
        for (file, known) in self.meta.files.iter().zip(&state.files) {
            let path = self.storage.root.join(&known.name);
            if known.status != Status::Done || self.mine.contains_key(&path) {
                continue;
            }
            if let Ok(found) = fs::read(&path) {
                let right = &self.content[file.start as usize..file.end() as usize];
                assert!(found == right, "{} counts as finished, but is wrong", known.name);
            }
        }
        for (path, content) in self.precious() {
            assert!(fs::read(path).is_ok_and(|found| found == *content), "{path:?} is not ours");
        }
    }

    /// In the end, all of it can be fetched, and only the user's files stay after a removal.
    pub fn finish(mut self) {
        for _ in 0..4 {
            let wanted: Vec<u32> = self.storage.wanted().ones().collect();
            let results = wanted.iter().map(|&piece| self.fetch(piece as u8, true));
            let fetched = results.collect::<io::Result<()>>().and_then(|()| self.storage.save(&self.host));
            if fetched.is_err() {
                let _ = self.storage.close_all(&self.host, false);
                self.start_again();
            }
            self.check();
        }
        assert!(self.storage.is_complete(), "it does not come to an end");
        self.storage.close_all(&self.host, true).expect("nothing is in the way");
        self.check();
        let place = place(&self.folder, &self.selected, &self.host);
        Storage::delete(self.meta.clone(), &place, true).expect("nothing is in the way");
        for path in files_below(&self.folder.0) {
            let may_stay = self.mine.contains_key(&path) || self.copies.contains(&path);
            assert!(may_stay, "{path:?} was left behind");
        }
        self.precious().for_each(|(path, _)| assert!(path.exists(), "{path:?} is not ours"));
    }

    /// An empty file holds nothing that could be lost.
    fn precious(&self) -> impl Iterator<Item = (&PathBuf, &Vec<u8>)> {
        self.mine.iter().filter(|(_, content)| !content.is_empty())
    }
}

fn place(folder: &Folder, selected: &[u32], host: &Host) -> TorrentPlace {
    TorrentPlace {
        content: Arc::new([]),
        directory: folder.0.clone(),
        name: "trial".into(),
        selected: Some(selected.to_vec()),
        resume: host.resume.lock().unwrap().clone(),
    }
}

fn files_below(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    entries.flat_map(|path| if path.is_dir() { files_below(&path) } else { vec![path] }).collect()
}
