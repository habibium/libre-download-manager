//! `data` holds the same few files, packed by Info-ZIP, 7-Zip, GNU tar and libarchive.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use ldm_archive::Error;

use crate::builders::{Tar, ZipEntry, gzip, zip};
use crate::support::*;

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

#[test]
fn from_all_kinds_of_programs() {
    let deep = format!("{}/{}/ü.txt", "long".repeat(20), "name".repeat(20));
    for name in ["info-zip.zip", "gnu.tar.gz", "pax.tar.bz2", "libarchive.tar.zst", "ustar.tar.xz", "7zip.7z"]
    {
        let place = Place::new();
        let content = place.unpack_file(&data(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(content.root, place.out().join("photos"), "{name}");
        assert_eq!(content.left_out, u64::from(cfg!(not(unix))), "{name}");
        let mut expected = vec![("a.txt", "hello\n"), ("run.sh", "#!/bin/sh\n")];
        let big = "x".repeat(5000);
        expected.push(("inner/big.txt", &big));
        if cfg!(unix) {
            expected.push(("link", "-> inner/big.txt"));
        }
        if name != "ustar.tar.xz" {
            expected.extend([("hard.txt", "hello\n"), (deep.as_str(), "deep\n")]);
        }
        assert_eq!(tree(&content.root), listed(&expected), "{name}");
        let modified = content.root.join("a.txt").metadata().unwrap().modified().unwrap();
        assert_eq!(modified, UNIX_EPOCH + Duration::from_secs(1_714_979_289), "{name}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mode = |name: &str| content.root.join(name).metadata().unwrap().permissions().mode();
            assert!(mode("run.sh") & 0o100 != 0 && mode("a.txt") & 0o111 == 0, "{name}");
        }
        assert!(place.host.finished.get() >= 3, "{name}");
        let (position, size) = (place.host.position.get(), data(name).metadata().unwrap().len());
        // The table of a ZIP archive does not count.
        assert!(
            if name.ends_with(".zip") { (1..size).contains(&position) } else { position == size },
            "{name}"
        );
    }
}

#[test]
fn less_common_methods() {
    let big = "x".repeat(5000);
    for name in ["Deflate64.zip", "BZip2.zip", "LZMA.zip", "ppmd.7z"] {
        let place = Place::new();
        let content = place.unpack_file(&data(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(tree(&place.out()).into_values().collect::<Vec<_>>(), [big.as_str()], "{name}");
        assert_eq!(content.bytes, 5000);
    }
    let place = Place::new();
    place.unpack_file(&data("bcj2.7z")).unwrap();
    let mut calls = Vec::new();
    for index in 0..2000u32 {
        let target = (0x1000 * (index % 7)).wrapping_sub(calls.len() as u32);
        calls.push(0xe8);
        calls.extend(target.to_le_bytes());
        calls.extend([(index % 251) as u8, 0x90]);
    }
    assert!(fs::read(place.out().join("calls.exe")).unwrap() == calls);
}

#[test]
fn passwords() {
    for name in ["encrypted.zip", "encrypted-aes.zip", "encrypted.7z", "encrypted-names.7z"] {
        let place = Place::new();
        let error = place.unpack_file(&data(name)).unwrap_err();
        assert!(matches!(error, Error::Encrypted), "{name}: {error:?}");
        assert!(tree(&place.out()).is_empty());
    }
}

#[test]
fn single_files() {
    let place = Place::new();
    let mut content = gzip(b"first ");
    content.extend(gzip(b"second"));
    // Fillers of old tape drives.
    content.extend([0; 100]);
    let content = place.unpack("notes.txt.gz", &content).unwrap();
    assert_eq!((content.root.as_path(), content.bytes), (place.out().as_path(), 12));
    assert_eq!(tree(&place.out()), listed(&[("notes.txt", "first second")]));

    // A tar archive without saying so.
    let place = Place::new();
    place.unpack("backup.gz", &gzip(&Tar::default().file("a", "1").finish())).unwrap();
    assert_eq!(tree(&place.out()), listed(&[("a", "1")]));
}

#[test]
fn only_a_folder_that_is_alone_is_left_out() {
    let place = Place::new();
    let archive = Tar::default().file("a/b", "1").file("c", "2").finish();
    assert_eq!(place.unpack("x.tar", &archive).unwrap().root, place.out());

    let place = Place::new();
    let archive = Tar::default().file("only", "1").finish();
    assert_eq!(place.unpack("x.tar", &archive).unwrap().root, place.out());

    let place = Place::new();
    let archive = Tar::default().entry(b'5', "./", "", b"").file("./a/b", "1").finish();
    assert_eq!(place.unpack("x.tar", &archive).unwrap().root, place.out().join("a"));

    // The link would be lost.
    let place = Place::new();
    let archive = Tar::default().file("a/b", "1").entry(b'2', "link", "a/b", b"").finish();
    assert_eq!(place.unpack("x.tar", &archive).unwrap().root, place.out());
}

#[test]
fn names_from_other_systems() {
    let place = Place::new();
    let mut old = ZipEntry::new("", b"1");
    old.name = b"alt\\gr\x81n.txt".into();
    let junk = ZipEntry::new("__MACOSX/alt/._x", b"junk");
    let content = place.unpack("x.zip", &zip(&[old, junk])).unwrap();
    assert_eq!(tree(&content.root), listed(&[("grün.txt", "1")]));
}

#[test]
fn in_front_of_and_after_an_archive() {
    let archive = zip(&[ZipEntry::new("a", b"1")]);
    let place = Place::new();
    let mut with_comment = archive.clone();
    let end = with_comment.len();
    with_comment[end - 2] = 5;
    with_comment.extend(b"hello");
    place.unpack("x.zip", &with_comment).unwrap();

    let place = Place::new();
    let mut appended = archive;
    appended.extend(b"something else");
    place.unpack("x.zip", &appended).unwrap();
    assert_eq!(tree(&place.out()), listed(&[("a", "1")]));
}

/// The number of entries has 16 bits, and programs that know nothing of ZIP64 write what remains of it.
#[test]
fn more_files_than_a_zip_can_count() {
    let mut place = Place::new();
    place.limits.entries = 100_000;
    let folder = |_| ZipEntry { is_deflated: false, ..ZipEntry::new("a/", b"") };
    let mut entries: Vec<_> = (0..65_536).map(folder).collect();
    entries.extend(["a/1", "a/2", "a/3"].map(|name| ZipEntry::new(name, b"x")));
    let content = place.unpack("x.zip", &zip(&entries)).unwrap();
    assert_eq!(content.left_out, 0);
    assert_eq!(tree(&content.root), listed(&[("1", "x"), ("2", "x"), ("3", "x")]));

    // One that is missing is still noticed.
    let mut archive = zip(&entries[65_530..]);
    let end = archive.len();
    archive[end - 12] += 1;
    assert!(matches!(Place::new().unpack("x.zip", &archive), Err(Error::Damaged)));
}

/// Whoever deletes archives after unpacking has to know.
#[test]
fn two_archives_in_one_file() {
    let zips = ["1", "2"].map(|name| zip(&[ZipEntry::new(name, b"x")]));
    let tars = ["1", "2"].map(|name| Tar::default().file(name, "x").finish());
    let seven = fs::read(data("ppmd.7z")).unwrap();
    let gzips = tars.each_ref().map(|tar| gzip(tar));
    let single = [gzip(b"x"), b"something else".to_vec()];
    for (name, parts) in [
        ("x.zip", zips),
        ("x.tar", tars),
        ("x.tgz", gzips),
        ("x.txt.gz", single),
        ("x.7z", [seven.clone(), seven]),
    ] {
        let place = Place::new();
        assert_eq!(place.unpack(name, &parts[0]).unwrap().left_out, 0, "{name}");
        let place = Place::new();
        assert_eq!(place.unpack(name, &parts.concat()).unwrap().left_out, 1, "{name}");
        assert_eq!(tree(&place.out()).len(), 1, "{name}");
    }
}

#[test]
fn an_empty_zip() {
    let place = Place::new();
    assert_eq!(place.unpack("x.zip", &zip(&[])).unwrap().bytes, 0);
}

#[test]
fn stopping() {
    let mut place = Place::new();
    place.host.stops_at = 1;
    for name in ["info-zip.zip", "gnu.tar.gz", "7zip.7z", "ustar.tar.xz"] {
        assert!(matches!(place.unpack_file(&data(name)), Err(Error::Stopped)), "{name}");
    }
}
