use std::sync::atomic::{AtomicBool, Ordering};

use ldm_testserver::Content;
use ldm_testserver::torrent::{TestFile, TestTorrent};
use tempfile::TempDir;

use super::*;

const KB: u64 = 1024;

#[derive(Default)]
struct Host {
    resume: Mutex<Option<Vec<u8>>>,
    name: Mutex<Option<String>>,
    is_broken: AtomicBool,
}

impl TorrentHost for Host {
    fn enter(&self, _: ldm_engine::TorrentPhase) {}

    fn save(&self, resume: Vec<u8>) -> io::Result<()> {
        if self.is_broken.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        *self.resume.lock().unwrap() = Some(resume);
        Ok(())
    }

    fn rename(&self, name: &str) -> io::Result<()> {
        *self.name.lock().unwrap() = Some(name.to_owned());
        Ok(())
    }
}

struct Fixture {
    torrent: TestTorrent,
    meta: Arc<Metainfo>,
    folder: TempDir,
    host: Host,
    selected: Option<Vec<u32>>,
}

impl Fixture {
    fn new(torrent: TestTorrent) -> Self {
        let meta = Arc::new(Metainfo::parse(&torrent.content()).unwrap());
        Self { torrent, meta, folder: tempfile::tempdir().unwrap(), host: Host::default(), selected: None }
    }

    fn place(&self) -> TorrentPlace {
        TorrentPlace {
            content: self.torrent.content().into(),
            directory: self.folder.path().to_owned(),
            name: self.host.name.lock().unwrap().clone().unwrap_or(self.torrent.name.clone()),
            selected: self.selected.clone(),
            resume: self.host.resume.lock().unwrap().clone(),
        }
    }

    fn open(&self) -> (Storage, Doubts) {
        Storage::open(self.meta.clone(), &self.place()).unwrap()
    }

    /// Everything that is wanted.
    fn fetch(&self, storage: &Storage, pieces: impl Iterator<Item = u32>) {
        for piece in pieces {
            let data = self.torrent.piece(piece);
            let blocks = data.chunks(BLOCK as usize).enumerate();
            let written: Vec<_> =
                blocks.map(|(block, data)| storage.write_block(piece, block as u32, data).unwrap()).collect();
            assert_eq!(written.last(), Some(&Written::Good));
        }
    }

    fn fetch_all(&self, storage: &Storage) {
        self.fetch(storage, storage.wanted().ones());
    }

    fn files(&self) -> Vec<String> {
        let mut found = Vec::new();
        list(self.folder.path(), "", &mut found);
        found.sort();
        found
    }
}

fn list(folder: &Path, prefix: &str, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let path = format!("{prefix}{}", entry.file_name().to_str().unwrap());
        if entry.file_type().unwrap().is_dir() {
            list(&entry.path(), &format!("{path}/"), found);
        } else {
            found.push(path);
        }
    }
}

fn three_files() -> TestTorrent {
    TestTorrent::folder(
        "Things",
        &[
            ("a.bin", Content::new(1, 100 * KB)),
            ("sub/b.bin", Content::new(2, 200 * KB)),
            ("c.bin", Content::new(3, 84 * KB)),
        ],
    )
}

#[test]
fn a_single_file_gets_its_name_at_the_end() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 500 * KB + 7)));
    let (storage, doubts) = f.open();
    assert!(doubts.pieces.is_empty());
    assert!(f.files().is_empty());
    f.fetch(&storage, 0..7);
    storage.save(&f.host).unwrap();
    assert_eq!(f.files(), ["a.bin.part"]);
    assert!(!storage.is_complete());
    assert_eq!(storage.progress(), (7 * 64 * KB, 500 * KB + 7));
    f.fetch(&storage, 7..8);
    assert_eq!(f.files(), ["a.bin.part"]);
    storage.save(&f.host).unwrap();
    assert!(storage.is_complete());
    assert_eq!(f.files(), ["a.bin"]);
    f.torrent.assert_files(f.folder.path());
    let mut data = vec![0; 100];
    storage.read(7, 5, &mut data).unwrap();
    assert_eq!(data, f.torrent.piece(7)[5..105]);
}

#[test]
fn nothing_is_overwritten() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 10 * KB)));
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    fs::write(f.folder.path().join("a.bin"), "mine").unwrap();
    storage.save(&f.host).unwrap();
    assert_eq!(f.files(), ["a (1).bin", "a.bin"]);
    assert_eq!(fs::read(f.folder.path().join("a.bin")).unwrap(), b"mine");
    assert_eq!(f.host.name.lock().unwrap().as_deref(), Some("a (1).bin"));
    storage.close_all(&f.host).unwrap();
    let (again, doubts) = f.open();
    assert!(again.is_complete() && doubts.pieces.is_empty());
}

#[test]
fn wrong_data_is_noticed() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 100 * KB)));
    let (storage, _) = f.open();
    let data = f.torrent.piece(0);
    let mut blocks: Vec<Vec<u8>> = data.chunks(BLOCK as usize).map(<[u8]>::to_vec).collect();
    blocks[2][100] ^= 1;
    let written: Vec<_> =
        (0..4).map(|block| storage.write_block(0, block, &blocks[block as usize]).unwrap()).collect();
    assert_eq!(written, [Written::More, Written::More, Written::More, Written::Bad]);
    assert_eq!(storage.progress().0, 0);
    f.fetch_all(&storage);
    storage.save(&f.host).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn only_selected_files_appear() {
    let mut f = Fixture::new(three_files());
    f.selected = Some(vec![1]);
    let (storage, _) = f.open();
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [1, 2, 3, 4]);
    assert_eq!(storage.progress(), (0, 200 * KB));
    f.fetch(&storage, 1..4);
    storage.save(&f.host).unwrap();
    assert_eq!(f.files(), ["Things/.unselected.part", "Things/sub/b.bin.part"]);
    f.fetch(&storage, 4..5);
    storage.save(&f.host).unwrap();
    assert!(storage.is_complete());
    assert_eq!(storage.progress(), (200 * KB, 200 * KB));
    assert_eq!(f.files(), ["Things/.unselected.part", "Things/sub/b.bin"]);
    // The pieces at the ends can still be sent, although they belong to others in part.
    for piece in [1, 4] {
        let mut data = vec![0; f.meta.piece_size(piece) as usize];
        storage.read(piece, 0, &mut data).unwrap();
        assert_eq!(data, f.torrent.piece(piece));
    }
    storage.close_all(&f.host).unwrap();
    assert_eq!(f.files(), ["Things/sub/b.bin"]);
    let (map, files) = storage.map_and_files();
    assert_eq!((map, files), (vec![100; 256], vec![0, 200 * KB, 0]));
    f.torrent.files[1].content.assert_file(&f.folder.path().join("Things/sub/b.bin"));

    // More of it later fetches what the neighbour needs once more, but does not touch the finished file.
    f.selected = Some(vec![0, 1]);
    let (storage, doubts) = f.open();
    assert!(doubts.pieces.is_empty());
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [0, 1]);
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    assert_eq!(f.files(), ["Things/a.bin", "Things/sub/b.bin"]);
    f.torrent.files[0].content.assert_file(&f.folder.path().join("Things/a.bin"));
    f.torrent.files[1].content.assert_file(&f.folder.path().join("Things/sub/b.bin"));
}

#[test]
fn the_selection_can_change_at_any_time() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, [0, 1, 2, 4, 5].into_iter());
    storage.write_block(3, 1, &f.torrent.piece(3)[BLOCK as usize..][..BLOCK as usize]).unwrap();
    storage.save(&f.host).unwrap();
    assert_eq!(
        f.files(),
        ["Things/a.bin", "Things/c.bin", "Things/sub/b.bin.part"].map(String::from).to_vec()
    );

    storage.select(&[0, 2]).unwrap();
    assert!(storage.is_complete());
    assert_eq!(f.files(), ["Things/.unselected.part", "Things/a.bin", "Things/c.bin"]);
    assert_eq!(storage.have().ones().collect::<Vec<_>>(), [0, 1, 4, 5], "shared pieces survive");
    for piece in [1, 4] {
        assert!(storage.matches(piece).unwrap());
    }
    storage.save(&f.host).unwrap();

    storage.select(&[0, 1, 2]).unwrap();
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [2, 3]);
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    assert_eq!(f.files(), ["Things/a.bin", "Things/c.bin", "Things/sub/b.bin"]);
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_selection_that_changed_while_nothing_ran_is_applied() {
    let mut f = Fixture::new(three_files());
    f.selected = Some(vec![0]);
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.save(&f.host).unwrap();
    drop(storage);
    f.selected = Some(vec![1, 2]);
    let (storage, doubts) = f.open();
    doubts.pieces.iter().for_each(|&piece| assert!(storage.check(piece)));
    assert!(storage.has(1), "its other half was among the leftovers");
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    assert_eq!(f.files(), ["Things/a.bin", "Things/c.bin", "Things/sub/b.bin"]);
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn progress_survives_a_regular_end() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..3);
    storage.write_block(3, 1, &f.torrent.piece(3)[BLOCK as usize..][..BLOCK as usize]).unwrap();
    let progress = storage.progress();
    storage.close_all(&f.host).unwrap();
    let (described, told) = Storage::describe(&f.meta, &f.place());
    assert_eq!(told, progress);
    assert_eq!(described.downloaded.iter().sum::<u64>(), progress.0);
    assert_eq!(described.downloaded[0], 100 * KB);
    assert_eq!((described.map[0], described.map[255]), (100, 0));

    let (storage, doubts) = f.open();
    assert!(doubts.pieces.is_empty(), "nothing has changed");
    assert_eq!(storage.progress(), progress);
    assert_eq!(storage.partial().len(), 1);
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_crash_loses_only_what_was_not_saved() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..3);
    storage.save(&f.host).unwrap();
    f.fetch(&storage, 3..4);
    drop(storage);
    let (storage, doubts) = f.open();
    assert!(doubts.is_sample && !doubts.pieces.is_empty());
    doubts.pieces.iter().for_each(|&piece| assert!(storage.check(piece)));
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [3, 4, 5]);
}

#[test]
fn a_crash_right_after_the_last_rename_is_understood() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 100 * KB)));
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    // Saves the state first, then gives up.
    let resume = storage.lock().encode(&[]);
    storage.save(&f.host).unwrap();
    *f.host.resume.lock().unwrap() = Some(resume);
    let (storage, _) = f.open();
    assert!(storage.is_complete());
    drop(storage);
    Storage::delete(&f.meta, &f.place(), true).unwrap();
    assert!(f.files().is_empty());
}

#[test]
fn a_full_disk_keeps_the_older_state() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..1);
    storage.save(&f.host).unwrap();
    f.fetch(&storage, 1..3);
    f.host.is_broken.store(true, Ordering::Relaxed);
    assert_eq!(storage.save(&f.host).unwrap_err().kind(), io::ErrorKind::StorageFull);
    f.host.is_broken.store(false, Ordering::Relaxed);
    assert_eq!(f.open().0.have().count(), 1);
    storage.save(&f.host).unwrap();
    assert_eq!(f.open().0.have().count(), 3);
}

#[test]
fn files_that_others_have_changed_are_checked_again() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..4);
    storage.close_all(&f.host).unwrap();
    let part = f.folder.path().join("Things/sub/b.bin.part");
    let mut bytes = fs::read(&part).unwrap();
    bytes[50 * KB as usize] ^= 1;
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&part, &bytes).unwrap();
    let (storage, doubts) = f.open();
    assert_eq!((doubts.pieces.clone(), doubts.is_sample), (vec![1, 2, 3], false));
    let good: Vec<_> = doubts.pieces.iter().map(|&piece| storage.check(piece)).collect();
    assert_eq!(good, [true, false, true]);
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [2, 4, 5]);
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_finished_file_belongs_to_the_user() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..3);
    storage.close_all(&f.host).unwrap();
    let path = f.folder.path().join("Things/a.bin");
    std::thread::sleep(std::time::Duration::from_millis(20));
    let mut mine = fs::read(&path).unwrap();
    mine[99 * KB as usize] = !mine[99 * KB as usize];
    fs::write(&path, &mine).unwrap();
    let (storage, doubts) = f.open();
    doubts.pieces.iter().for_each(|&piece| {
        storage.check(piece);
    });
    // Piece 1 holds the end of the changed file and the start of an unfinished one.
    assert!(storage.wanted().get(1) && !storage.wanted().get(0));
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    assert_eq!(fs::read(&path).unwrap(), mine);
    f.torrent.files[1].content.assert_file(&f.folder.path().join("Things/sub/b.bin"));
}

#[test]
fn deleted_files_are_fetched_again() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..4);
    storage.close_all(&f.host).unwrap();
    fs::remove_file(f.folder.path().join("Things/a.bin")).unwrap();
    let (storage, _) = f.open();
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [0, 1, 4, 5]);
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_missing_drive_is_no_reason_to_start_over() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..1);
    storage.close_all(&f.host).unwrap();
    let place = TorrentPlace { directory: f.folder.path().join("unplugged"), ..f.place() };
    let error = Storage::open(f.meta.clone(), &place).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::NotConnected);
}

#[test]
fn unknown_data_is_checked() {
    let f = Fixture::new(three_files());
    f.torrent.write_files(f.folder.path());
    let folder = f.folder.path().join("Things");
    fs::rename(folder.join("sub/b.bin"), folder.join("sub/b.bin.part")).unwrap();
    // The state was lost, the data was not.
    let (storage, doubts) = f.open();
    assert_eq!(doubts.pieces, [0, 1, 2, 3, 4, 5]);
    let good: Vec<_> = doubts.pieces.iter().map(|&piece| storage.check(piece)).collect();
    assert_eq!(good, [true; 6]);
    storage.save(&f.host).unwrap();
    assert!(storage.is_complete());
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_foreign_file_with_the_same_name_and_length_stays() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 100 * KB)));
    let path = f.folder.path().join("a.bin");
    fs::write(&path, vec![7; 100 * KB as usize]).unwrap();
    let (storage, doubts) = f.open();
    doubts.pieces.iter().for_each(|&piece| assert!(!storage.check(piece)));
    assert!(!storage.is_complete());
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    assert_eq!(f.files(), ["a (1).bin", "a.bin"]);
    assert_eq!(fs::read(&path).unwrap(), vec![7; 100 * KB as usize]);
}

#[test]
fn removal_leaves_foreign_files_alone() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..3);
    storage.close_all(&f.host).unwrap();
    drop(storage);
    let folder = f.folder.path().join("Things");
    fs::write(folder.join("sub/mine.txt"), "mine").unwrap();
    // Has the name of a file that is not there yet.
    fs::write(folder.join("c.bin"), "mine as well").unwrap();
    Storage::delete(&f.meta, &f.place(), false).unwrap();
    assert_eq!(f.files(), ["Things/a.bin", "Things/c.bin", "Things/sub/mine.txt"]);
    Storage::delete(&f.meta, &f.place(), true).unwrap();
    assert_eq!(f.files(), ["Things/c.bin", "Things/sub/mine.txt"]);
    fs::remove_file(folder.join("c.bin")).unwrap();
    fs::remove_file(folder.join("sub/mine.txt")).unwrap();
    Storage::delete(&f.meta, &f.place(), true).unwrap();
    assert!(!folder.exists() && f.folder.path().exists());
}

#[test]
fn padding_and_empty_files() {
    let mut torrent = TestTorrent::folder(
        "Padded",
        &[
            ("a", Content::new(1, 10 * KB)),
            ("pad", Content::new(0, 54 * KB)),
            ("b", Content::new(2, 70 * KB)),
            ("empty", Content::new(3, 0)),
        ],
    );
    torrent.files[1] = TestFile { is_padding: true, ..torrent.files[1].clone() };
    let f = Fixture::new(torrent);
    let (storage, _) = f.open();
    storage.save(&f.host).unwrap();
    assert_eq!(f.files(), ["Padded/empty"]);
    assert_eq!(storage.progress(), (0, 80 * KB));
    f.fetch_all(&storage);
    storage.close_all(&f.host).unwrap();
    assert_eq!(f.files(), ["Padded/a", "Padded/b", "Padded/empty"]);
    f.torrent.assert_files(f.folder.path());
    let mut piece = vec![1; 64 * KB as usize];
    storage.read(0, 0, &mut piece).unwrap();
    assert_eq!(piece, f.torrent.piece(0));
}

#[test]
fn many_small_files_need_few_handles() {
    let names: Vec<String> = (0..500).map(|index| format!("{}/{index}", index % 7)).collect();
    let files: Vec<_> =
        names.iter().enumerate().map(|(i, name)| (name.as_str(), Content::new(i as u64, 3 * KB))).collect();
    let f = Fixture::new(TestTorrent::folder("Many", &files));
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    assert!(storage.handles.lock().unwrap().len() <= MAX_HANDLES);
    storage.close_all(&f.host).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn damaged_state_is_ignored() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..2);
    storage.close_all(&f.host).unwrap();
    let good = f.host.resume.lock().unwrap().clone().unwrap();
    for bad in [&good[..good.len() / 2], b"", b"de", b"d7:versioni99ee"] {
        *f.host.resume.lock().unwrap() = Some(bad.to_vec());
        let (storage, doubts) = f.open();
        doubts.pieces.iter().for_each(|&piece| {
            storage.check(piece);
        });
        assert!(!storage.is_complete());
    }
}
