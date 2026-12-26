use ldm_archive::Error;

use crate::builders::{Tar, ZipEntry, gzip, zip};
use crate::support::*;

#[test]
fn names_that_lead_out() {
    for name in ["../evil", "a/../../evil", "a/..", "..", "a/b/../../../evil"] {
        let place = Place::new();
        let error = place.unpack("x.tar", &Tar::default().file(name, "x").finish()).unwrap_err();
        assert!(matches!(error, Error::Unsafe), "{name}: {error:?}");
        let error = place.unpack("x.zip", &zip(&[ZipEntry::new(name, b"x")])).unwrap_err();
        assert!(matches!(error, Error::Unsafe), "{name}: {error:?}");
        let error =
            place.unpack("x.zip", &zip(&[ZipEntry::new(&name.replace('/', "\\"), b"x")])).unwrap_err();
        assert!(matches!(error, Error::Unsafe), "{name}: {error:?}");
    }
    let deep = "a/".repeat(100);
    let archive = zip(&[ZipEntry::new(&deep, b"")]);
    assert!(matches!(Place::new().unpack("x.zip", &archive), Err(Error::Unsafe)));
}

#[test]
fn absolute_names_begin_in_the_folder() {
    let place = Place::new();
    let archive = Tar::default().file("/etc/passwd", "x").file("//b", "y").finish();
    place.unpack("x.tar", &archive).unwrap();
    assert_eq!(tree(&place.out()), listed(&[("etc/passwd", "x"), ("b", "y")]));
}

#[test]
fn links_that_lead_out() {
    let place = Place::new();
    let archive = Tar::default()
        .file("d/file", "x")
        .entry(b'2', "absolute", "/etc", b"")
        .entry(b'2', "d/up", "../..", b"")
        .entry(b'2', "d/ok", "../d/file", b"")
        .entry(b'2', "l", "d", b"")
        // Leads out if `l` leads into another folder.
        .entry(b'2', "detour", "l/../../precious", b"")
        .entry(b'1', "hard", "../precious", b"");
    let error = place.unpack("x.tar", &archive.finish()).unwrap_err();
    assert!(matches!(error, Error::Unsafe));

    let place = Place::new();
    let archive = Tar::default()
        .file("d/file", "x")
        .entry(b'2', "absolute", "/etc", b"")
        .entry(b'2', "d/up", "../..", b"")
        .entry(b'2', "d/ok", "../d/file", b"")
        .entry(b'2', "detour", "d/../../precious", b"")
        .entry(b'1', "hard", "/precious", b"");
    let content = place.unpack("x.tar", &archive.finish()).unwrap();
    let left_out = if cfg!(unix) { 4 } else { 5 };
    assert_eq!(content.left_out, left_out);
    let mut expected = vec![("d/file", "x")];
    if cfg!(unix) {
        expected.push(("d/ok", "-> ../d/file"));
    }
    assert_eq!(tree(&place.out()), listed(&expected));
}

/// Its folder is lifted by one, so a link that was fine leads out afterwards.
#[test]
fn links_out_of_the_only_folder() {
    let place = Place::new();
    let archive = Tar::default().file("top/a", "x").entry(b'2', "top/link", "../top/a", b"").finish();
    let content = place.unpack("x.tar", &archive).unwrap();
    assert_eq!((content.left_out, tree(&content.root)), (1, listed(&[("a", "x")])));
}

#[test]
fn nothing_is_written_through_a_link() {
    for target in ["..", ".", "real"] {
        let place = Place::new();
        let archive = Tar::default()
            .file("real/kept", "x")
            .entry(b'2', "link", target, b"")
            .file("link/precious", "evil")
            .finish();
        let content = place.unpack("x.tar", &archive).unwrap();
        assert_eq!(content.left_out, 1);
        assert_eq!(tree(&place.out()), listed(&[("real/kept", "x"), ("link/precious", "evil")]));
    }
    let place = Place::new();
    let archive =
        Tar::default().entry(b'2', "link", "../precious", b"").file("link", "evil").file("b", "").finish();
    place.unpack("x.tar", &archive).unwrap();
    assert_eq!(tree(&place.out()), listed(&[("link", "evil"), ("b", "")]));
}

#[test]
fn devices_are_left_out() {
    let place = Place::new();
    let archive = Tar::default()
        .entry(b'3', "tty", "", b"")
        .entry(b'4', "sda", "", b"")
        .entry(b'6', "pipe", "", b"")
        .file("a", "x")
        .finish();
    assert_eq!(place.unpack("x.tar", &archive).unwrap().left_out, 3);
    assert_eq!(tree(&place.out()), listed(&[("a", "x")]));
}

#[test]
fn the_same_name_twice() {
    let place = Place::new();
    let archive = Tar::default().file("a.txt", "1").file("a.txt", "2").file("a.txt", "3").finish();
    place.unpack("x.tar", &archive).unwrap();
    assert_eq!(tree(&place.out()), listed(&[("a.txt", "1"), ("a (1).txt", "2"), ("a (2).txt", "3")]));

    let archive = Tar::default().file("a", "1").file("a/b", "2").finish();
    assert!(matches!(Place::new().unpack("x.tar", &archive), Err(Error::Damaged)));
}

#[test]
fn names_with_zeros_and_nothing_else() {
    let place = Place::new();
    let entries = [ZipEntry::new("a\0b", b"1"), ZipEntry::new("\0", b"2")];
    place.unpack("x.zip", &zip(&entries)).unwrap();
    assert_eq!(tree(&place.out()), listed(&[("a_b", "1"), ("_", "2")]));
    assert!(Place::new().unpack("x.zip", &zip(&[ZipEntry::new("./", b"")])).is_ok());
    assert!(Place::new().unpack("x.tar", &Tar::default().file(".", "x").finish()).is_err());
}

#[test]
fn bombs() {
    let zeros = vec![0; 20_000_000];
    // It says so itself.
    let place = Place::new();
    let archive = zip(&[ZipEntry::new("a", &zeros)]);
    assert!(archive.len() < 30_000);
    assert!(matches!(place.unpack("x.zip", &archive), Err(Error::TooLarge)));
    assert!(tree(&place.out()).is_empty());

    // It lies.
    let place = Place::new();
    let archive = zip(&[ZipEntry { size: Some(100), ..ZipEntry::new("a", &zeros) }]);
    let error = place.unpack("x.zip", &archive).unwrap_err();
    assert!(matches!(error, Error::TooLarge | Error::Damaged), "{error:?}");
    let written = place.out().join("a").metadata().unwrap().len();
    assert!(written <= LIMITS.bytes, "{written}");

    // Nobody can know.
    let place = Place::new();
    assert!(matches!(place.unpack("a.gz", &gzip(&zeros)), Err(Error::TooLarge)));
    assert!(place.out().join("a").metadata().unwrap().len() <= LIMITS.bytes);

    // Outside of files.
    let mut tar = Tar::default();
    tar.header(b'5', "a", "", zeros.len() as u64);
    tar.data(&zeros);
    assert!(matches!(Place::new().unpack("a.tgz", &gzip(&tar.finish())), Err(Error::TooLarge)));
    let mut tar = Tar::default().file("a", "x").finish();
    tar.extend(&zeros);
    assert!(matches!(Place::new().unpack("a.tgz", &gzip(&tar)), Err(Error::TooLarge)));
}

#[test]
fn the_same_data_many_times() {
    let mut entries = vec![ZipEntry::new("a0", &[0; 100_000])];
    for index in 1..50 {
        entries.push(ZipEntry { like: Some(0), ..ZipEntry::new(&format!("a{index}"), &[0; 100_000]) });
    }
    assert!(matches!(Place::new().unpack("x.zip", &zip(&entries)), Err(Error::Damaged)));
}

#[test]
fn too_many() {
    let names: Vec<_> = (0..1001).map(|index| ZipEntry::new(&format!("{index}"), b"")).collect();
    let place = Place::new();
    assert!(matches!(place.unpack("x.zip", &zip(&names)), Err(Error::TooMany)));
    assert!(tree(&place.out()).is_empty());
    for kind in *b"05213x" {
        let tar = (0..1001).fold(Tar::default(), |tar, index| tar.entry(kind, &index.to_string(), "x", b""));
        assert!(matches!(Place::new().unpack("a.tgz", &gzip(&tar.finish())), Err(Error::TooMany)), "{kind}");
    }
}

#[test]
fn memory() {
    let mut place = Place::new();
    place.limits.memory = 1024 * 1024;
    let frame = |window: u8| {
        // A frame that names its window, with a single block of one byte.
        [0x28, 0xb5, 0x2f, 0xfd, 0x00, window, 0x09, 0x00, 0x00, b'x']
    };
    assert!(place.unpack("a.zst", &frame(0x50)).is_ok());
    assert!(matches!(place.unpack("b.zst", &frame(0xa0)), Err(Error::NeedsMemory)));
}

#[test]
fn other_files() {
    let page = b"<!doctype html><title>Log in</title>".repeat(30);
    assert!(matches!(Place::new().unpack("a.zip", &page), Err(Error::NotAnArchive)));
    assert!(matches!(Place::new().unpack("a.tar", b""), Err(Error::NotAnArchive)));
    assert!(matches!(Place::new().unpack("a.zip", b"Rar!\x1a\x07\x01\x00abc"), Err(Error::Rar)));
    assert!(matches!(Place::new().unpack("a.tgz", &gzip(b"not a tar archive")), Err(Error::Damaged)));
}
