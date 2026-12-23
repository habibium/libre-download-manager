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

    /// Also returns the pieces that have to be compared.
    fn open(&self) -> (Storage, Vec<u32>) {
        Storage::open(self.meta.clone(), &self.place(), &self.host).unwrap()
    }

    /// With everything compared that has to be. Also returns the pieces that were wrong.
    fn reopen(&self) -> (Storage, Vec<u32>) {
        let (storage, doubts) = self.open();
        let wrong = doubts.into_iter().filter(|&piece| !storage.check(piece).unwrap()).collect();
        storage.accept();
        (storage, wrong)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Changes a file that is there, and with it its time.
    fn edit(&self, name: &str, change: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut bytes = fs::read(self.path(name)).unwrap();
        change(&mut bytes);
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(self.path(name), &bytes).unwrap();
        bytes
    }

    fn delete(&self, finished: bool) {
        Storage::delete(self.meta.clone(), &self.place(), finished).unwrap();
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
    assert!(doubts.is_empty());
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
    storage.close_all(&f.host, true).unwrap();
    let (again, doubts) = f.open();
    assert!(again.is_complete() && doubts.is_empty());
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
    storage.close_all(&f.host, true).unwrap();
    assert_eq!(f.files(), ["Things/sub/b.bin"]);
    let (map, files) = storage.map_and_files();
    assert_eq!((map, files), (vec![100; 256], vec![0, 200 * KB, 0]));
    f.torrent.files[1].content.assert_file(&f.folder.path().join("Things/sub/b.bin"));

    // More of it later fetches what the neighbour needs once more, but does not touch the finished file.
    f.selected = Some(vec![0, 1]);
    let (storage, doubts) = f.open();
    assert!(doubts.is_empty());
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [0, 1]);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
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

    storage.select(&[0, 2], &f.host).unwrap();
    assert!(storage.is_complete());
    assert_eq!(f.files(), ["Things/.unselected.part", "Things/a.bin", "Things/c.bin"]);
    assert_eq!(storage.have().ones().collect::<Vec<_>>(), [0, 1, 4, 5], "shared pieces survive");
    for piece in [1, 4] {
        assert!(storage.matches(piece).unwrap());
    }
    storage.save(&f.host).unwrap();

    storage.select(&[0, 1, 2], &f.host).unwrap();
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [2, 3]);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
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
    let (storage, wrong) = f.reopen();
    assert!(wrong.is_empty() && storage.has(1), "its other half was among the leftovers");
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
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
    storage.close_all(&f.host, true).unwrap();
    let (described, told) = Storage::describe(&f.meta, &f.place());
    assert_eq!(told, progress);
    assert_eq!(described.downloaded.iter().sum::<u64>(), progress.0);
    assert_eq!(described.downloaded[0], 100 * KB);
    assert_eq!((described.map[0], described.map[255]), (100, 0));

    let (storage, doubts) = f.open();
    assert!(doubts.is_empty(), "nothing has changed");
    assert_eq!(storage.progress(), progress);
    assert_eq!(storage.partial().len(), 1);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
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
    assert_eq!(doubts, [1, 2], "a.bin was not touched since then");
    doubts.iter().for_each(|&piece| assert!(storage.check(piece).unwrap()));
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [3, 4, 5]);
}

#[test]
fn a_crash_right_after_the_last_rename_is_understood() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 100 * KB)));
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    // Saves the state first, then gives up.
    let resume = storage.lock().encode();
    storage.save(&f.host).unwrap();
    *f.host.resume.lock().unwrap() = Some(resume);
    let (storage, wrong) = f.reopen();
    assert!(storage.is_complete() && wrong.is_empty());
    drop(storage);
    f.delete(true);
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
    storage.close_all(&f.host, true).unwrap();
    f.edit("Things/sub/b.bin.part", |bytes| bytes[50 * KB as usize] ^= 1);
    let (storage, doubts) = f.open();
    assert_eq!(doubts, [1, 2, 3]);
    let good: Vec<_> = doubts.iter().map(|&piece| storage.check(piece).unwrap()).collect();
    assert_eq!(good, [true, false, true]);
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [2, 4, 5]);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_finished_file_belongs_to_the_user() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..3);
    storage.close_all(&f.host, true).unwrap();
    let path = f.path("Things/a.bin");
    let mine = f.edit("Things/a.bin", |bytes| bytes[99 * KB as usize] ^= 0xff);
    let (storage, wrong) = f.reopen();
    assert_eq!(wrong, [1]);
    // Piece 1 holds the end of the changed file and the start of an unfinished one.
    assert!(storage.wanted().get(1) && !storage.wanted().get(0));
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    assert_eq!(fs::read(&path).unwrap(), mine);
    f.torrent.files[1].content.assert_file(&f.folder.path().join("Things/sub/b.bin"));
}

#[test]
fn deleted_files_are_fetched_again() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..4);
    storage.close_all(&f.host, true).unwrap();
    fs::remove_file(f.folder.path().join("Things/a.bin")).unwrap();
    let (storage, _) = f.open();
    assert_eq!(storage.wanted().ones().collect::<Vec<_>>(), [0, 1, 4, 5]);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_missing_drive_is_no_reason_to_start_over() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..1);
    storage.close_all(&f.host, true).unwrap();
    let place = TorrentPlace { directory: f.folder.path().join("unplugged"), ..f.place() };
    let error = Storage::open(f.meta.clone(), &place, &f.host).err().unwrap();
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
    assert_eq!(doubts, [0, 1, 2, 3, 4, 5]);
    assert!(doubts.iter().all(|&piece| storage.check(piece).unwrap()));
    storage.accept();
    storage.save(&f.host).unwrap();
    assert!(storage.is_complete());
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_foreign_file_with_the_same_name_and_length_stays() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 100 * KB)));
    let path = f.folder.path().join("a.bin");
    fs::write(&path, vec![7; 100 * KB as usize]).unwrap();
    let (storage, wrong) = f.reopen();
    assert_eq!(wrong, [0, 1]);
    assert!(!storage.is_complete());
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    assert_eq!(f.files(), ["a (1).bin", "a.bin"]);
    assert_eq!(fs::read(&path).unwrap(), vec![7; 100 * KB as usize]);
}

#[test]
fn removal_leaves_foreign_files_alone() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..3);
    storage.close_all(&f.host, true).unwrap();
    drop(storage);
    let folder = f.folder.path().join("Things");
    fs::write(folder.join("sub/mine.txt"), "mine").unwrap();
    // Has the name of a file that is not there yet.
    fs::write(folder.join("c.bin"), "mine as well").unwrap();
    f.delete(false);
    assert_eq!(f.files(), ["Things/a.bin", "Things/c.bin", "Things/sub/mine.txt"]);
    f.delete(true);
    assert_eq!(f.files(), ["Things/c.bin", "Things/sub/mine.txt"]);
    fs::remove_file(folder.join("c.bin")).unwrap();
    fs::remove_file(folder.join("sub/mine.txt")).unwrap();
    f.delete(true);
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
    storage.close_all(&f.host, true).unwrap();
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
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn damaged_state_is_ignored() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..2);
    storage.close_all(&f.host, true).unwrap();
    let good = f.host.resume.lock().unwrap().clone().unwrap();
    for bad in [&good[..good.len() / 2], b"", b"de", b"d7:versioni99ee"] {
        *f.host.resume.lock().unwrap() = Some(bad.to_vec());
        let (storage, _) = f.reopen();
        assert!(!storage.is_complete());
    }
}

/// More files than may be open at the same time.
fn many_files() -> TestTorrent {
    let names: Vec<String> = (0..60).map(|index| format!("{index:02}")).collect();
    let files: Vec<_> =
        names.iter().zip(1..).map(|(name, seed)| (name.as_str(), Content::new(seed, 128 * KB))).collect();
    TestTorrent::folder("Many", &files)
}

/// Whatever has its final name is right.
fn assert_no_wrong_files(f: &Fixture) {
    for file in &f.torrent.files {
        let path = f.path(&f.torrent.name).join(file.path.join("/"));
        if path.exists() {
            file.content.assert_file(&path);
        }
    }
}

#[test]
fn files_that_are_moved_away_are_never_replaced_by_empty_ones() {
    let f = Fixture::new(many_files());
    let (storage, _) = f.open();
    f.fetch(&storage, (0..120).step_by(2));
    storage.save(&f.host).unwrap();
    // Windows refuses this while any of the files is open.
    #[cfg(windows)]
    storage.handles.lock().unwrap().clear();
    fs::rename(f.path("Many"), f.path("Elsewhere")).unwrap();
    // Of the first files, no handle is left.
    let error = storage.write_block(1, 0, &f.torrent.piece(1)[..BLOCK as usize]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    storage.close_all(&f.host, false).unwrap();
    assert!(!f.path("Many").exists());

    // Trying again fetches all of it.
    let (storage, _) = f.reopen();
    assert_eq!(storage.wanted().count(), 120);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn a_file_that_is_gone_does_not_get_its_name() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 100 * KB)));
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    fs::remove_file(f.path("a.bin.part")).unwrap();
    assert_eq!(storage.save(&f.host).unwrap_err().kind(), io::ErrorKind::NotFound);
    storage.close_all(&f.host, false).unwrap();
    assert!(f.files().is_empty());
    let (storage, _) = f.reopen();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

/// As if the folder had been moved to another drive and back.
#[test]
fn a_copy_that_lacks_the_latest_data_does_not_get_the_name() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 200 * KB)));
    let (storage, _) = f.open();
    f.fetch(&storage, 0..2);
    let copy = fs::read(f.path("a.bin.part")).unwrap();
    fs::rename(f.path("a.bin.part"), f.path("away")).unwrap();
    fs::write(f.path("a.bin.part"), copy).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    // Goes to the file that has another name now.
    f.fetch(&storage, 2..4);
    assert_eq!(storage.save(&f.host).unwrap_err().kind(), io::ErrorKind::NotFound);
    let _ = storage.close_all(&f.host, false);
    let (storage, _) = f.reopen();
    assert_eq!(storage.have().ones().collect::<Vec<_>>(), [0, 1]);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn leftovers_that_are_gone_are_not_replaced_by_empty_ones() {
    let mut f = Fixture::new(three_files());
    f.selected = Some(vec![0]);
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.save(&f.host).unwrap();
    fs::remove_file(f.path("Things/.unselected.part")).unwrap();
    storage.handles.lock().unwrap().clear();
    storage.select(&[0, 1], &f.host).unwrap();
    assert!(storage.wanted().get(1), "the part of b.bin in it is lost");
    f.fetch(&storage, 1..4);
    // This one reaches into a file that nobody wants.
    let error = storage.write_block(4, 3, &f.torrent.piece(4)[3 * BLOCK as usize..]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    storage.close_all(&f.host, false).unwrap();
    f.selected = Some(vec![0, 1]);
    let (storage, _) = f.reopen();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    assert_no_wrong_files(&f);
    assert_eq!(f.files(), ["Things/a.bin", "Things/sub/b.bin"]);
}

/// The saved state may never claim what was deleted since.
#[test]
fn a_file_that_is_dropped_and_wanted_again_survives_a_crash() {
    let f = Fixture::new(TestTorrent::folder(
        "Things",
        &[("a.bin", Content::new(1, 2048 * KB)), ("b.bin", Content::new(2, 2048 * KB))],
    ));
    let (storage, _) = f.open();
    f.fetch(&storage, 0..30);
    storage.save(&f.host).unwrap();
    let is_claimed = |piece| State::load(&f.meta, &f.place()).have.get(piece);
    assert!(is_claimed(5));
    f.host.is_broken.store(true, Ordering::Relaxed);
    storage.select(&[1], &f.host).unwrap_err();
    assert!(f.path("Things/a.bin.part").exists(), "without a new state, the old one still counts");
    f.host.is_broken.store(false, Ordering::Relaxed);
    drop(storage);
    let (storage, _) = f.reopen();
    storage.select(&[1], &f.host).unwrap();
    assert!(!is_claimed(5) && !f.path("Things/a.bin.part").exists());
    storage.select(&[0, 1], &f.host).unwrap();
    f.fetch(&storage, 0..1);
    // The process is killed here.
    drop(storage);
    let (storage, _) = f.reopen();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

#[test]
fn an_empty_file_of_somebody_else_is_not_ours() {
    let f = Fixture::new(TestTorrent::folder(
        "Things",
        &[("a.bin", Content::new(1, 10 * KB)), ("empty", Content::new(2, 0))],
    ));
    let (storage, _) = f.open();
    f.host.is_broken.store(true, Ordering::Relaxed);
    storage.save(&f.host).unwrap_err();
    f.host.is_broken.store(false, Ordering::Relaxed);
    *f.host.resume.lock().unwrap() = Some(State::load(&f.meta, &f.place()).encode());
    drop(storage);
    fs::remove_file(f.path("Things/empty.part")).unwrap();
    fs::write(f.path("Things/empty"), "").unwrap();
    let (storage, _) = f.reopen();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.delete(true);
    assert_eq!(f.files(), ["Things/empty"]);
}

/// Between the last save and the deletion.
#[test]
fn a_dropped_file_does_not_stay_after_a_crash() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 2..3);
    storage.save(&f.host).unwrap();
    let part = f.path("Things/sub/b.bin.part");
    let content = fs::read(&part).unwrap();
    storage.lock().compare_selection(&f.meta, Some(&[0, 2]));
    storage.lock().files[1].selected = false;
    storage.lock().forget_inside(&f.meta, 1);
    storage.lock().is_changed = true;
    storage.save(&f.host).unwrap();
    drop(storage);
    assert_eq!(fs::read(&part).unwrap(), content);
    let mut f = f;
    f.selected = Some(vec![0, 2]);
    drop(f.open());
    assert!(!part.exists());
}

#[test]
fn what_has_arrived_while_a_file_is_finished_is_only_claimed_once_it_is_on_disk() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..2);
    storage.save(&f.host).unwrap();
    assert!(storage.lock().dirty.is_empty());
    // a.bin has got its name, and with it the state was saved again.
    let saved = State::load(&f.meta, &f.place());
    assert_eq!((saved.files[0].status, saved.have.count()), (Status::Done, 2));
    assert!(saved.files[1].modified.is_some());
}

#[test]
fn a_finished_file_may_change_its_length() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    let mine = f.edit("Things/a.bin", |bytes| bytes.extend(b"my own words"));
    let (storage, _) = f.reopen();
    assert!(storage.is_complete() && !storage.has(0) && storage.has(3));
    storage.close_all(&f.host, true).unwrap();
    assert_eq!(fs::read(f.path("Things/a.bin")).unwrap(), mine);
    assert_eq!(f.files(), ["Things/a.bin", "Things/c.bin", "Things/sub/b.bin"]);
    // Only without it, it is fetched again.
    fs::remove_file(f.path("Things/a.bin")).unwrap();
    let (storage, _) = f.reopen();
    assert!(!storage.is_complete());
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

/// The piece at the border can never be right with it, and that is nobody's fault.
#[test]
fn a_finished_file_may_change_while_its_neighbour_is_loading() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, [0, 1, 4, 5].into_iter());
    storage.save(&f.host).unwrap();
    // Its part of piece 1 is fetched again.
    storage.lock().forget_piece(&f.meta, 1);
    let mine = f.edit("Things/a.bin", |bytes| bytes[99 * KB as usize] ^= 0xff);
    fs::remove_file(f.path("Things/c.bin")).unwrap();
    let write = |piece: u32| {
        let data = f.torrent.piece(piece);
        let blocks = data.chunks(BLOCK as usize).zip(0..);
        blocks.map(|(data, block)| storage.write_block(piece, block, data).unwrap()).last()
    };
    assert_eq!(write(1), Some(Written::Spoiled));
    assert!(!storage.have().get(0) && !storage.wanted().get(0));
    assert_eq!(write(1), Some(Written::Good));
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    assert_eq!(fs::read(f.path("Things/a.bin")).unwrap(), mine);
    f.torrent.files[1].content.assert_file(&f.path("Things/sub/b.bin"));
}

/// The piece that would show the change is gone with its other half.
#[test]
fn a_change_may_come_out_later() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    let mine = f.edit("Things/a.bin", |bytes| bytes[99 * KB as usize] ^= 0xff);
    fs::remove_file(f.path("Things/sub/b.bin")).unwrap();
    // Also if the engine starts again in between.
    f.reopen().0.close_all(&f.host, true).unwrap();
    let (storage, wrong) = f.reopen();
    assert!(wrong.is_empty());
    let write = || {
        let data = f.torrent.piece(1);
        let blocks = data.chunks(BLOCK as usize).zip(0..);
        blocks.map(|(data, block)| storage.write_block(1, block, data).unwrap()).last()
    };
    assert_eq!([write(), write()], [Some(Written::Spoiled), Some(Written::Good)]);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.delete(true);
    assert_eq!(f.files(), ["Things/a.bin"]);
    assert_eq!(fs::read(f.path("Things/a.bin")).unwrap(), mine);
}

#[test]
fn an_innocent_neighbour_stays_ours() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    let mine = f.edit("Things/a.bin", |bytes| bytes[99 * KB as usize] ^= 0xff);
    let (storage, wrong) = f.reopen();
    assert_eq!(wrong, [1]);
    let statuses: Vec<Status> = storage.lock().files.iter().map(|file| file.status).collect();
    assert_eq!(statuses, [Status::Foreign, Status::Done, Status::Done]);
    storage.close_all(&f.host, true).unwrap();
    f.delete(true);
    assert_eq!(f.files(), ["Things/a.bin"]);
    assert_eq!(fs::read(f.path("Things/a.bin")).unwrap(), mine);
}

#[test]
fn removal_takes_no_partial_file_of_others() {
    let f = Fixture::new(TestTorrent::file("movie.mkv", Content::new(1, 100 * KB)));
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    fs::write(f.path("movie.mkv.part"), "of another program").unwrap();
    f.delete(false);
    assert_eq!(f.files(), ["movie.mkv", "movie.mkv.part"]);
    f.delete(true);
    assert_eq!(f.files(), ["movie.mkv.part"]);

    let mut f = Fixture::new(three_files());
    f.selected = Some(vec![0]);
    let (storage, _) = f.open();
    f.fetch(&storage, 0..1);
    storage.close_all(&f.host, true).unwrap();
    fs::write(f.path("Things/c.bin.part"), "of another program").unwrap();
    f.delete(true);
    assert_eq!(f.files(), ["Things/c.bin.part"]);
}

#[test]
fn removal_leaves_files_that_the_user_has_edited() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    // Nothing has looked at it since then. Another time alone is no edit.
    f.edit("Things/a.bin", |bytes| bytes[0] ^= 0xff);
    f.edit("Things/c.bin", |_| {});
    f.delete(true);
    assert_eq!(f.files(), ["Things/a.bin"]);
}

#[test]
fn an_interrupted_check_leaves_its_doubts() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..4);
    storage.close_all(&f.host, true).unwrap();
    f.edit("Things/sub/b.bin.part", |bytes| bytes[50 * KB as usize] ^= 1);
    // The new choice is saved at once, the doubts are not over.
    let mut f = f;
    f.selected = Some(vec![1]);
    drop(f.open());
    f.selected = Some(vec![0, 1]);
    drop(f.open());
    let (storage, wrong) = f.reopen();
    assert_eq!(wrong, [2]);
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    assert_no_wrong_files(&f);
}

#[test]
fn a_file_that_was_chosen_right_before_a_crash_leaves_nothing_behind() {
    let mut f = Fixture::new(three_files());
    f.selected = Some(vec![0]);
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.save(&f.host).unwrap();
    storage.select(&[0, 2], &f.host).unwrap();
    f.fetch(&storage, 5..6);
    assert!(f.path("Things/c.bin.part").exists());
    drop(storage);
    drop(f.open());
    assert_eq!(f.files(), ["Things/.unselected.part", "Things/a.bin"]);
}

#[test]
fn a_partial_file_that_was_cut_is_noticed() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 2..3);
    storage.save(&f.host).unwrap();
    File::options().write(true).open(f.path("Things/sub/b.bin.part")).unwrap().set_len(100).unwrap();
    storage.handles.lock().unwrap().clear();
    let error = storage.write_block(3, 0, &f.torrent.piece(3)[..BLOCK as usize]).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    let (storage, _) = f.reopen();
    assert!(!storage.has(2));
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

/// Otherwise it would neither be asked for nor compared again.
#[test]
fn a_piece_that_was_never_compared_is_fetched_again() {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, [0, 3].into_iter());
    storage.lock().partial.insert(2, Bitfield::full(4));
    storage.save(&f.host).unwrap();
    let (storage, _) = f.reopen();
    assert!(storage.has(3) && storage.partial().is_empty() && storage.wanted().get(2));

    // Its other half is gone when the last block arrives.
    let data = f.torrent.piece(1);
    let blocks: Vec<&[u8]> = data.chunks(BLOCK as usize).collect();
    (0..3).for_each(|block| assert!(storage.write_block(1, block, blocks[block as usize]).is_ok()));
    let (part, away) = (f.path("Things/a.bin.part"), f.path("away"));
    fs::rename(&part, &away).unwrap();
    storage.handles.lock().unwrap().clear();
    assert!(storage.write_block(1, 3, blocks[3]).is_err());
    fs::rename(&away, &part).unwrap();
    assert!(storage.partial().is_empty() && storage.wanted().get(1));
    storage.close_all(&f.host, false).unwrap();
    let (storage, _) = f.reopen();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.torrent.assert_files(f.folder.path());
}

/// The piece at the border went with the leftovers, so nothing can show the edit.
#[test]
fn removal_leaves_files_that_cannot_be_compared() {
    let mut f = Fixture::new(three_files());
    f.selected = Some(vec![0]);
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.close_all(&f.host, true).unwrap();
    f.edit("Things/a.bin", |bytes| bytes[99 * KB as usize] ^= 0xff);
    f.delete(true);
    assert_eq!(f.files(), ["Things/a.bin"]);
}

#[test]
fn an_empty_file_that_is_chosen_later_is_finished() {
    let mut f = Fixture::new(TestTorrent::folder(
        "Things",
        &[("a.bin", Content::new(1, 10 * KB)), ("empty", Content::new(2, 0))],
    ));
    f.selected = Some(vec![0]);
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    storage.save(&f.host).unwrap();
    storage.select(&[0, 1], &f.host).unwrap();
    storage.save(&f.host).unwrap();
    assert!(storage.is_complete());
    assert_eq!(f.files(), ["Things/a.bin", "Things/empty"]);
}

/// Compares what is in doubt. Nothing is saved after an error, as in a real run.
fn compare(storage: &Storage, doubts: &[u32]) -> io::Result<()> {
    doubts.iter().try_for_each(|&piece| storage.check(piece).map(|_| ()))
}

/// A finished file and an unfinished one that both have to be compared at the next start.
fn doubtful() -> Fixture {
    let f = Fixture::new(three_files());
    let (storage, _) = f.open();
    f.fetch(&storage, 0..4);
    storage.save(&f.host).unwrap();
    drop(storage);
    f.edit("Things/a.bin", |_| {});
    f.edit("Things/sub/b.bin.part", |_| {});
    f
}

/// Everything is still there and right, once it can be read again.
fn assert_nothing_is_lost(f: &Fixture) {
    let (storage, wrong) = f.reopen();
    assert!(wrong.is_empty());
    assert_eq!(storage.have().ones().collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert_eq!(storage.lock().files[0].status, Status::Done);
}

#[test]
fn a_drive_that_vanishes_while_files_are_compared_costs_nothing() {
    let f = doubtful();
    let (storage, doubts) = f.open();
    assert_eq!(doubts, [0, 1, 2, 3]);
    #[cfg(windows)]
    storage.handles.lock().unwrap().clear();
    fs::rename(f.path("Things"), f.path("away")).unwrap();
    assert!(compare(&storage, &doubts).is_err());
    fs::rename(f.path("away"), f.path("Things")).unwrap();
    assert_nothing_is_lost(&f);
}

/// What cannot be read right now is not gone.
#[cfg(unix)]
#[test]
fn files_that_cannot_be_read_cost_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let f = doubtful();
    let folder = f.path("Things");
    let lock = |mode: u32| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    let is_denied = |result: io::Result<()>| result.unwrap_err().kind() == io::ErrorKind::PermissionDenied;
    let (storage, doubts) = f.open();
    lock(0);
    if fs::read_dir(&folder).is_ok() {
        return eprintln!("nothing is locked for this user");
    }
    // While they are compared, before that, and when they are to be deleted.
    assert!(is_denied(compare(&storage, &doubts)));
    assert!(is_denied(Storage::open(f.meta.clone(), &f.place(), &f.host).map(|_| ())));
    assert!(is_denied(Storage::delete(f.meta.clone(), &f.place(), true)));
    lock(0o755);
    assert_nothing_is_lost(&f);

    // While the neighbour of a finished file is loading.
    let (storage, _) = f.reopen();
    storage.lock().forget_piece(&f.meta, 1);
    let data = f.torrent.piece(1);
    let blocks: Vec<&[u8]> = data.chunks(BLOCK as usize).collect();
    (0..3).for_each(|block| assert!(storage.write_block(1, block, blocks[block as usize]).is_ok()));
    storage.close(Home::File(0));
    lock(0);
    assert!(is_denied(storage.write_block(1, 3, blocks[3]).map(|_| ())));
    lock(0o755);
    assert_eq!(storage.lock().files[0].status, Status::Done);
    storage.close_all(&f.host, false).unwrap();
    f.fetch(&f.reopen().0, 1..2);
}

/// As from a backup that keeps the times.
#[test]
fn an_older_copy_with_the_right_time_is_noticed_after_an_error() {
    let mut files = vec![("big.bin".to_owned(), Content::new(1, 512 * KB))];
    files.extend((0..40).map(|n| (format!("s{n:02}.bin"), Content::new(n + 2, 64 * KB))));
    let files: Vec<_> = files.iter().map(|(name, content)| (name.as_str(), *content)).collect();
    let f = Fixture::new(TestTorrent::folder("Things", &files));
    let (storage, _) = f.open();
    f.fetch(&storage, 0..1);
    storage.save(&f.host).unwrap();
    let (part, copy) = (f.path("Things/big.bin.part"), f.path("copy"));
    fs::copy(&part, &copy).unwrap();
    let time = fs::metadata(&part).unwrap().modified().unwrap();
    File::options().write(true).open(&copy).unwrap().set_modified(time).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    f.fetch(&storage, 1..4);
    // More files than may be open, so that this one has to be opened again.
    f.fetch(&storage, 8..42);
    fs::rename(&copy, &part).unwrap();
    assert!(storage.write_block(4, 0, &f.torrent.piece(4)[..BLOCK as usize]).is_err());
    storage.close_all(&f.host, false).unwrap();
    let (storage, wrong) = f.reopen();
    assert_eq!(wrong, [1, 2, 3]);
    f.fetch_all(&storage);
    storage.save(&f.host).unwrap();
    f.torrent.assert_files(f.folder.path());
}

/// The state only knows of the new name once that is safely on disk.
#[test]
fn a_file_can_be_read_while_it_gets_its_name() {
    let f = Fixture::new(TestTorrent::file("a.bin", Content::new(1, 100 * KB)));
    let (storage, _) = f.open();
    f.fetch_all(&storage);
    let mut data = vec![0; 100];
    storage.close(Home::File(0));
    fs::rename(f.path("a.bin.part"), f.path("a.bin")).unwrap();
    storage.read(1, 5, &mut data).unwrap();
    assert_eq!(data, f.torrent.piece(1)[5..105]);
    // What somebody else has put there is not sent.
    fs::rename(f.path("a.bin"), f.path("away")).unwrap();
    fs::write(f.path("a.bin"), vec![1; 100 * KB as usize]).unwrap();
    assert!(storage.read(1, 5, &mut data).is_err());
}

/// As in a real run, where others ask for what is there all the time.
#[test]
fn files_can_be_read_while_they_get_their_names_and_places() {
    let files: Vec<_> =
        (0..12).map(|n| (format!("{n}.bin"), Content::new(n + 1, 37 * KB + n * 29 * KB))).collect();
    let files: Vec<_> = files.iter().map(|(name, content)| (name.as_str(), *content)).collect();
    let f = Fixture::new(TestTorrent::folder("Things", &files).piece_length(32 * 1024));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    for _ in 0..8 {
        *f.host.resume.lock().unwrap() = None;
        let _ = fs::remove_dir_all(f.path("Things"));
        let (storage, _) = f.open();
        let is_over = AtomicBool::new(false);
        let goes_on = || !is_over.load(Ordering::Relaxed) && std::time::Instant::now() < end;
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while goes_on() {
                    storage.save(&f.host).unwrap();
                }
            });
            scope.spawn(|| {
                while goes_on() {
                    for piece in storage.have().ones() {
                        let mut data = vec![0; f.meta.block_size(piece, 0) as usize];
                        if storage.read_for_others(piece, 0, &mut data).unwrap() {
                            assert!(data == f.torrent.piece(piece)[..data.len()]);
                        }
                    }
                }
            });
            for turn in 0..8 {
                f.fetch(&storage, storage.wanted().ones().take(8));
                let is_chosen = |file: &u32| !(file + turn).is_multiple_of(3);
                storage.select(&(0..12).filter(is_chosen).collect::<Vec<_>>(), &f.host).unwrap();
            }
            storage.select(&(0..12).collect::<Vec<_>>(), &f.host).unwrap();
            f.fetch_all(&storage);
            is_over.store(true, Ordering::Relaxed);
        });
        storage.close_all(&f.host, true).unwrap();
        f.torrent.assert_files(f.folder.path());
    }
}
