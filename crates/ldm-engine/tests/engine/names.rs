use std::fs;
use std::path::PathBuf;

use ldm_engine::types::DownloadState;
use ldm_testserver::{Resource, content_for};

use crate::support::*;

/// Downloads into a folder of its own and returns the name of the only file there.
async fn name_of(t: &Fixture, folder: &str, resource: Resource, url: &str, filename: Option<&str>) -> String {
    let path = url.split(['?', '#']).next().unwrap();
    let file = t.server.mount(path, resource);
    let directory = t.downloads().join(folder);
    let id = t
        .add_request(request(t.server.url(url), |r| {
            r.directory = Some(directory.clone());
            r.filename = filename.map(Into::into);
        }))
        .await;
    let info = t.delivers(id, file.content()).await;
    assert_eq!(files_in(&directory), [info.filename.as_str()]);
    info.filename
}

#[test]
fn from_content_disposition() {
    run(async {
        let t = Fixture::new().await;
        let cases: &[(&str, &str)] = &[
            ("attachment; filename=report.pdf", "report.pdf"),
            ("attachment; filename=\"annual report 2026.pdf\"", "annual report 2026.pdf"),
            ("attachment;filename=\"a;b=c.txt\"", "a;b=c.txt"),
            ("ATTACHMENT; FileName=\"case.txt\"; size=5", "case.txt"),
            ("inline; filename=\"inline.txt\"", "inline.txt"),
            (
                "attachment; filename*=UTF-8''%E0%A6%AC%E0%A6%BE%E0%A6%82%E0%A6%B2%E0%A6%BE%20%E2%98%95.zip",
                "বাংলা ☕.zip",
            ),
            ("attachment; filename=\"wrong.zip\"; filename*=utf-8'en'right.zip", "right.zip"),
            ("attachment; filename*=UTF-8''right.zip; filename=\"wrong.zip\"", "right.zip"),
            ("attachment; filename=\"raw-ü.txt\"", "raw-ü.txt"),
            ("attachment", "fallback.bin"),
            ("attachment; filename=\"\"", "fallback.bin"),
            ("complete nonsense \" ; ==", "fallback.bin"),
        ];
        for (index, (header, expected)) in cases.iter().enumerate() {
            let resource = Resource::new(content_for("/", 2 * KB)).disposition(*header);
            let name =
                name_of(&t, &index.to_string(), resource, &format!("/{index}/fallback.bin"), None).await;
            assert_eq!(name, *expected, "{header}");
        }
    });
}

#[test]
fn hostile_names_stay_in_the_folder() {
    run(async {
        let t = Fixture::new().await;
        let long = format!("attachment; filename=\"{}.zip\"", "ä".repeat(3000));
        let cases: &[&[u8]] = &[
            b"attachment; filename=\"../../evil.sh\"",
            b"attachment; filename=\"/etc/passwd\"",
            b"attachment; filename=\"..\"",
            b"attachment; filename=\".\"",
            b"attachment; filename=\"/\"",
            b"attachment; filename=\"a/../../b\"",
            b"attachment; filename=\"..\\..\\evil.bat\"",
            b"attachment; filename=\"tab\there\"",
            b"attachment; filename=\"\xff\xfe.txt\"",
            b"attachment; filename=\"   \"",
            b"attachment; filename*=UTF-8''..%2F..%2Fevil.sh",
            b"attachment; filename*=UTF-8''%00%0A.txt",
            b"attachment; filename*=UTF-8''%E2%80%AEgpj.exe",
            b"attachment; filename*=UTF-8''%ZZ%",
            b"attachment; filename=\"~\"",
            long.as_bytes(),
        ];
        for (index, header) in cases.iter().enumerate() {
            let folder = index.to_string();
            let resource = Resource::new(content_for("/", 2 * KB)).disposition(*header);
            let name = name_of(&t, &folder, resource, &format!("/{index}/fallback.bin"), None).await;
            assert!(!name.trim().is_empty() && name != "." && name != "..", "{name:?}");
            assert!(name.len() <= 255, "{} bytes", name.len());
            assert!(!name.contains(['/', '\0']) && !name.chars().any(char::is_control), "{name:?}");
            assert!(!name.contains('\u{202e}'), "bidirectional override in {name:?}");
            if index == cases.len() - 1 {
                assert!(name.ends_with(".zip") && name.starts_with("ää"), "{name:?}");
            }
        }
        let expected: Vec<PathBuf> = tree(&t.downloads()).into_iter().collect();
        let outside = tree(t.root()).into_iter().filter(|path| !path.starts_with(t.state_dir()));
        assert_eq!(outside.collect::<Vec<_>>(), expected);
        assert_eq!(expected.len(), cases.len());
    });
}

/// Not valid HTTP, so refusing the whole answer is fine as well.
#[test]
fn raw_control_characters() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_retries = Some(1))).await;
        let headers: [&[u8]; 2] =
            [b"attachment; filename=\"a\0b.txt\"", b"attachment; filename=\"a\x01\x1b[31m\x7f.txt\""];
        for (index, header) in headers.into_iter().enumerate() {
            let path = format!("/{index}/a.bin");
            let file = t.server.mount(&path, Resource::new(content_for("/", 2 * KB)).disposition(header));
            let id = t.add(file.url()).await;
            let info = t.wait(id, "an end", |info| info.state.is_finished()).await;
            assert!(!info.filename.chars().any(char::is_control), "{:?}", info.filename);
            assert_eq!(t.files().len(), usize::from(info.state == DownloadState::Completed));
            t.engine.remove(id, true).await.unwrap();
        }
    });
}

#[test]
fn from_the_url() {
    run(async {
        let t = Fixture::new().await;
        let cases = [
            ("/a/b/file.tar.gz", "file.tar.gz"),
            ("/caf%C3%A9%20menu.bin", "café menu.bin"),
            ("/plain.iso?token=/x/../y.zip&a=b", "plain.iso"),
            ("/plus+sign.txt", "plus+sign.txt"),
            ("/before.txt#after.zip", "before.txt"),
        ];
        for (index, (url, expected)) in cases.into_iter().enumerate() {
            let resource = Resource::new(content_for("/", 2 * KB));
            assert_eq!(name_of(&t, &index.to_string(), resource, url, None).await, expected);
        }
        for (index, url) in
            ["/", "/%2e%2e%2f%2e%2e%2fevil", "/a%2Fb.bin", "/%00", "/folder/"].into_iter().enumerate()
        {
            let resource = Resource::new(content_for("/", 2 * KB));
            let name = name_of(&t, &format!("odd-{index}"), resource, url, None).await;
            assert!(!name.is_empty() && !name.contains(['/', '\0']), "{url}: {name:?}");
        }
    });
}

#[test]
fn from_the_request() {
    run(async {
        let t = Fixture::new().await;
        let resource =
            || Resource::new(content_for("/", 2 * KB)).disposition("attachment; filename=server.bin");
        assert_eq!(name_of(&t, "a", resource(), "/a.bin", Some("Mine.iso")).await, "Mine.iso");
        for (index, name) in ["../../x.sh", "/tmp/x.sh", "", "..", "a\nb"].into_iter().enumerate() {
            let result = name_of(&t, &format!("odd-{index}"), resource(), "/b.bin", Some(name)).await;
            assert!(
                !result.is_empty() && result != ".." && !result.contains(['/', '\n']),
                "{name:?}: {result:?}"
            );
        }
    });
}

#[test]
fn existing_files_are_never_overwritten() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", MB);
        fs::write(t.downloads().join("a.bin"), "precious").unwrap();
        let mut names = Vec::new();
        for _ in 0..2 {
            let id = t.add(file.url()).await;
            names.push(t.delivers(id, file.content()).await.filename);
        }
        assert_eq!(names, ["a (1).bin", "a (2).bin"]);
        assert_eq!(fs::read(t.downloads().join("a.bin")).unwrap(), b"precious");
        assert_eq!(t.files(), ["a (1).bin", "a (2).bin", "a.bin"]);
    });
}

/// The state is private, the finished file is as visible as any other.
#[cfg(unix)]
#[test]
fn finished_files_have_ordinary_permissions() {
    use std::os::unix::fs::PermissionsExt;

    run(async {
        let t = Fixture::new().await;
        let id = t.add(t.server.file("/a.bin", KB).url()).await;
        let path = t.completed(id).await.path();
        let ordinary = t.downloads().join("ordinary");
        fs::write(&ordinary, "").unwrap();
        let mode = |path: &PathBuf| fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(&path), mode(&ordinary));
    });
}

#[test]
fn a_file_that_appears_during_the_download_is_kept() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 6 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(MB));
        let id = t.add(file.url()).await;
        t.progress(id, 2 * MB).await;
        assert!(!t.downloads().join("a.bin").exists(), "visible before it is complete");
        fs::write(t.downloads().join("a.bin"), "precious").unwrap();
        file.update(|resource| resource.throttle = 0);
        let info = t.delivers(id, content).await;
        assert_ne!(info.filename, "a.bin");
        assert_eq!(fs::read(t.downloads().join("a.bin")).unwrap(), b"precious");
        assert_eq!(t.files().len(), 2);
    });
}

#[test]
fn simultaneous_downloads_of_the_same_name() {
    run(async {
        let t = Fixture::with(patch(|s| s.max_concurrent = Some(5))).await;
        let mut files = Vec::new();
        for index in 0..5 {
            let path = format!("/{index}/same.bin");
            files.push(t.server.mount(&path, Resource::new(content_for(&path, 3 * MB)).throttle(2 * MB)));
        }
        let adds = files.iter().map(|file| {
            let (engine, request) = (t.engine.clone(), request(file.url(), |_| {}));
            tokio::spawn(async move { engine.add(request).await.unwrap().id })
        });
        let adds: Vec<_> = adds.collect();
        for (add, file) in adds.into_iter().zip(&files) {
            t.delivers(add.await.unwrap(), file.content()).await;
        }
        assert_eq!(t.files().len(), 5, "{:?}", t.files());
    });
}

#[test]
fn folders() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.bin", MB);
        let directory = t.root().join("new/folder with spaces");
        let id = t.add_request(request(file.url(), |r| r.directory = Some(directory.clone()))).await;
        let info = t.delivers(id, file.content()).await;
        assert_eq!(info.path(), directory.join("a.bin"));

        let impossible = file.clone();
        let blocked = t.root().join("downloads/blocker");
        fs::write(&blocked, "a file, not a folder").unwrap();
        if let Ok(info) =
            t.engine.add(request(impossible.url(), |r| r.directory = Some(blocked.join("x")))).await
        {
            t.failed(info.id).await;
        }
        assert!(t.engine.add(request(file.url(), |r| r.directory = Some("relative".into()))).await.is_err());
    });
}
