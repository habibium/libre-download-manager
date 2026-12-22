//! What only Windows knows.

use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::Path;

use ldm_testserver::{Resource, content_for};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_SPARSE_FILE;

use crate::support::*;

fn mark(path: &Path) -> String {
    fs::read_to_string(format!("{}:Zone.Identifier", path.display())).unwrap()
}

/// Wine keeps files where they cannot have a mark.
#[test]
fn finished_files_carry_the_mark_of_the_web() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", MB);
        let file = t.server.mount("/a.bin", Resource::new(content));
        let url = file.url().replace("://", "://me:topsecret@") + "?token=topsecret";
        let id = t
            .add_request(request(url, |r| {
                r.referrer = Some("https://example.com/page?session=topsecret#part".into());
            }))
            .await;
        let path = t.delivers(id, content).await.path();
        assert_eq!(t.files(), ["a.bin"]);
        if ldm_windows::is_wine() {
            return;
        }
        let expected = format!(
            "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://example.com/page\r\nHostUrl={}\r\n",
            t.server.url("/a.bin")
        );
        assert_eq!(mark(&path), expected);
    });
}

/// Windows does not mount disk images that are marked as sparse.
#[test]
fn finished_files_are_not_sparse() {
    run(async {
        let t = Fixture::new().await;
        for (name, size) in [("/a.iso", 20 * MB + 1), ("/empty.iso", 0)] {
            let file = t.server.file(name, size);
            let id = t.add(file.url()).await;
            let path = t.delivers(id, file.content()).await.path();
            let attributes = fs::metadata(path).unwrap().file_attributes();
            assert_eq!(attributes & FILE_ATTRIBUTE_SPARSE_FILE, 0, "{name}");
        }
    });
}

#[test]
fn names_that_mean_something_to_windows() {
    run(async {
        let t = Fixture::new().await;
        let cases = [
            ("con", "_con"),
            ("NUL.txt", "_NUL.txt"),
            ("com1.zip", "_com1.zip"),
            ("a.txt:evil.exe", "a.txt_evil.exe"),
            ("dots...", "dots"),
            ("spaces.txt  ", "spaces.txt"),
            ("link.lnk", "link.lnk.download"),
        ];
        for (wanted, expected) in cases {
            let file = t.server.file(&format!("/{expected}"), KB);
            let id = t.add_request(request(file.url(), |r| r.filename = Some(wanted.into()))).await;
            assert_eq!(t.delivers(id, file.content()).await.filename, expected);
        }
        assert_eq!(t.files().len(), cases.len());
    });
}

#[test]
fn names_that_differ_only_in_case_are_the_same() {
    run(async {
        let t = Fixture::new().await;
        let (lower, upper) = (t.server.file("/same.bin", MB), t.server.file("/SAME.bin", MB));
        let ids = [t.add(lower.url()).await, t.add(upper.url()).await];
        t.delivers(ids[0], lower.content()).await;
        t.delivers(ids[1], upper.content()).await;
        assert_eq!(t.files().len(), 2, "{:?}", t.files());
    });
}

#[test]
fn long_paths() {
    run(async {
        let t = Fixture::new().await;
        let directory = (0..6).fold(t.downloads(), |path, _| path.join("x".repeat(60)));
        assert!(directory.as_os_str().len() > 300);
        let file = t.server.file(&format!("/{}.bin", "y".repeat(150)), 3 * MB);
        for _ in 0..2 {
            let id = t.add_request(request(file.url(), |r| r.directory = Some(directory.clone()))).await;
            let path = t.delivers(id, file.content()).await.path();
            assert!(ldm_windows::is_wine() || mark(&path).contains("ZoneId=3"));
        }
        assert_eq!(files_in(&directory).len(), 2);
    });
}
