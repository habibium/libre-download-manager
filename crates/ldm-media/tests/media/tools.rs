//! The programs themselves: which one to take, and how our own come and go.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime};

use ldm_engine::types::{AddRequest, DownloadState, MediaRequest, MediaTools, ToolOrigin};
use ldm_engine::{Engine, Error};
use ldm_media::{Bundled, Options};
use ldm_testserver::{Body, Handle, Resource, TestServer, sha256_file};
use tokio::time::sleep;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::support::*;

/// As on the page of the project, under `/yt-dlp` for example.
struct Releases {
    server: TestServer,
    root: std::path::PathBuf,
}

impl Releases {
    async fn new() -> Self {
        Self { server: TestServer::start().await, root: new_root() }
    }

    fn address(&self, project: &str) -> String {
        self.server.url(&format!("/{project}"))
    }

    fn mount(&self, path: &str, content: Vec<u8>) -> Handle {
        self.server.mount(path, Resource { body: Body::Bytes(content.into()), ..Resource::html("") })
    }

    /// Publishes a fake that says it is this version. Returns its archive.
    fn publish(&self, project: &str, version: &str) -> Handle {
        let path = self.root.join(format!("{project}-{version}.zip"));
        let mut writer = ZipWriter::new(File::create(&path).unwrap());
        let options = SimpleFileOptions::default().unix_permissions(0o755);
        writer.start_file(program_name(), options).unwrap();
        writer.write_all(&fs::read(env!("CARGO_BIN_EXE_ldm-fake-yt-dlp")).unwrap()).unwrap();
        writer.start_file("version", options).unwrap();
        writer.write_all(version.as_bytes()).unwrap();
        writer.finish().unwrap();
        self.publish_file(project, version, archive_name(), &path)
    }

    fn publish_file(&self, project: &str, version: &str, name: &str, path: &Path) -> Handle {
        let sums = format!("{}  other\n{}  {name}\n", "0".repeat(64), sha256_file(path).unwrap());
        self.mount(&format!("/{project}/releases/download/{version}/SHA2-256SUMS"), sums.into_bytes());
        let latest = format!("/{project}/releases/download/{version}/SHA2-256SUMS");
        self.server.mount(
            &format!("/{project}/releases/latest/download/SHA2-256SUMS"),
            Resource::redirect(302, self.server.url(&latest)),
        );
        self.mount(&format!("/{project}/releases/download/{version}/{name}"), fs::read(path).unwrap())
    }
}

fn archive_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "aarch64") => "yt-dlp_linux_aarch64.zip",
        ("macos", _) => "yt-dlp_macos.zip",
        ("windows", "aarch64") => "yt-dlp_win_arm64.zip",
        ("windows", _) => "yt-dlp_win.zip",
        _ => "yt-dlp_linux.zip",
    }
}

fn program_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "aarch64") => "yt-dlp_linux_aarch64",
        ("macos", _) => "yt-dlp_macos",
        ("windows", "aarch64") => "yt-dlp_arm64.exe",
        ("windows", _) => "yt-dlp.exe",
        _ => "yt-dlp_linux",
    }
}

/// Without yt-dlp, but with the other two, so that nobody asks GitHub for them.
async fn without_yt_dlp(releases: &Releases) -> Fixture {
    let root = new_root();
    install_fakes(&root.join("bin"), &["ffmpeg", "qjs"]);
    let engine = Engine::open(config(&root, with(releases, &root))).await.unwrap();
    Fixture { engine, root }
}

fn with(releases: &Releases, root: &Path) -> Options {
    Options { releases: releases.address("yt-dlp"), nightly: releases.address("nightly"), ..options(root) }
}

async fn installed(engine: &Engine) -> MediaTools {
    for _ in 0..2000 {
        let tools = engine.media_tools().await;
        if tools.progress.is_none() {
            return tools;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("the installation does not end");
}

#[test]
fn nothing_there() {
    run(async {
        let releases = Releases::new().await;
        releases.publish("yt-dlp", "2026.12.12");
        let fixture = without_yt_dlp(&releases).await;
        let tools = fixture.engine.media_tools().await;
        assert!(tools.is_supported && !tools.is_ready && tools.progress.is_none());
        assert!((10_000_000..100_000_000).contains(&tools.download_size), "{}", tools.download_size);
        let origins: Vec<ToolOrigin> = tools.tools.iter().map(|tool| tool.origin).collect();
        assert_eq!(origins, [ToolOrigin::Missing, ToolOrigin::System, ToolOrigin::System]);
        let request = AddRequest { media: Some(MediaRequest::default()), ..AddRequest::new(video(&[])) };
        assert!(matches!(fixture.engine.add(request).await, Err(Error::NeedsTools)));
        assert!(matches!(fixture.engine.inspect_media(&video(&[]), vec![]).await, Err(Error::NeedsTools)));
        assert!(fixture.engine.list().is_empty());
        sleep(Duration::from_millis(200)).await;
        assert!(releases.server.hits().is_empty(), "the user has not agreed to anything");
    });
}

#[test]
fn without_a_client() {
    run(async {
        let root = new_root();
        let engine =
            Engine::open(ldm_engine::EngineConfig::new(root.join("s"), root.join("d"))).await.unwrap();
        assert!(!engine.media_tools().await.is_supported);
        assert!(matches!(engine.inspect_media(&video(&[]), vec![]).await, Err(Error::NeedsTools)));
        assert!(matches!(engine.install_media_tools().await, Err(Error::NeedsTools)));
    });
}

#[test]
fn install_use_and_remove() {
    run(async {
        let releases = Releases::new().await;
        let archive = releases.publish("yt-dlp", "2026.12.12");
        archive.update(|resource| {
            *resource = resource.clone().drop_after(100_000, 2).throttle(3_000_000);
        });
        let mut fixture = without_yt_dlp(&releases).await;
        let tools = fixture.engine.install_media_tools().await.unwrap();
        assert!(tools.progress.is_some() && !tools.is_ready);
        // Asking twice changes nothing.
        fixture.engine.install_media_tools().await.unwrap();
        let mut last = 0.0;
        while let Some(progress) = fixture.engine.media_tools().await.progress {
            assert!((last..=1.0).contains(&progress), "{progress} after {last}");
            last = progress;
            sleep(Duration::from_millis(20)).await;
        }
        assert!(last > 0.0);
        let tools = fixture.engine.media_tools().await;
        assert_eq!((tools.error.as_deref(), tools.is_ready), (None, true));
        assert_eq!(
            (tools.tools[0].origin, tools.tools[0].version.as_deref()),
            (ToolOrigin::Own, Some("2026.12.12"))
        );
        assert!(archive.hits().iter().skip(1).all(|hit| hit.range().is_some()), "it did not go on");
        let folder = fixture.root.join("state/tools");
        assert_eq!(files_in(&folder), ["checked", "yt-dlp-2026.12.12"]);

        let id = fixture.add(video(&[("parts", "1:3000000"), ("rate", "500000")])).await;
        fixture.progress(id, 50_000).await;
        let error = fixture.engine.remove_media_tools().await.unwrap_err();
        assert!(error.to_string().contains("right now"), "{error}");
        assert!(folder.join("yt-dlp-2026.12.12").exists());
        fixture.engine.pause(id).await.unwrap();

        fixture.engine.shutdown().await;
        fs::create_dir(folder.join(".new-yt-dlp-2027.1.1")).unwrap();
        fixture.engine = Engine::open(config(&fixture.root, with(&releases, &fixture.root))).await.unwrap();
        assert!(!folder.join(".new-yt-dlp-2027.1.1").exists());
        assert!(!fixture.engine.remove_media_tools().await.unwrap().is_ready);
        assert!(files_in(&folder).is_empty());
        fixture.engine.resume(id).await.unwrap();
        assert_eq!(fixture.failed(id).await, "the programs for videos are missing");
    });
}

#[test]
fn a_damaged_download_is_refused() {
    run(async {
        let releases = Releases::new().await;
        let archive = releases.publish("yt-dlp", "2026.12.12");
        archive.update(|resource| *resource = resource.clone().damage(5000..5001));
        let fixture = without_yt_dlp(&releases).await;
        fixture.engine.install_media_tools().await.unwrap();
        let tools = installed(&fixture.engine).await;
        let error = tools.error.unwrap();
        assert_eq!(error, "yt-dlp could not be fetched: the file does not match its checksum");
        assert!(!tools.is_ready && files_in(&fixture.root.join("state/tools")).is_empty());

        // Something that is no program at all.
        let path = releases.root.join("bad.zip");
        let mut writer = ZipWriter::new(File::create(&path).unwrap());
        writer.start_file(program_name(), SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
        // The shell complains about the second word, after the path of the file with the version in it.
        writer.write_all(b"\nldm-no-such-program 1").unwrap();
        writer.finish().unwrap();
        releases.publish_file("yt-dlp", "2026.12.13", archive_name(), &path);
        fixture.engine.install_media_tools().await.unwrap();
        let tools = installed(&fixture.engine).await;
        assert!(tools.error.unwrap().ends_with("it does not start on this computer"));
        assert!(!tools.is_ready && files_in(&fixture.root.join("state/tools")).is_empty());

        releases.server.set_offline(true);
        fixture.engine.install_media_tools().await.unwrap();
        assert!(installed(&fixture.engine).await.error.unwrap().contains("could not be fetched"));
    });
}

#[test]
fn removing_ends_an_installation() {
    run(async {
        let releases = Releases::new().await;
        let archive = releases.publish("yt-dlp", "2026.12.12");
        archive.update(|resource| *resource = resource.clone().throttle(100_000));
        let fixture = without_yt_dlp(&releases).await;
        fixture.engine.install_media_tools().await.unwrap();
        eventually("the download", || archive.sent() > 50_000).await;
        let tools = fixture.engine.remove_media_tools().await.unwrap();
        assert_eq!((tools.progress, tools.error, tools.is_ready), (None, None, false));
        assert!(files_in(&fixture.root.join("state/tools")).is_empty());
    });
}

#[test]
fn old_ones_of_the_system() {
    run(async {
        let fixture = Fixture::new().await;
        let version = fixture.root.join("bin/version");
        for (text, is_ready, note) in [
            ("2025.01.01", false, "Too old for most sites"),
            ("2025.12.08", true, "Old. Some sites may not work with it"),
        ] {
            fs::write(&version, text).unwrap();
            // The engine asks a program again only after that has changed.
            let program = fixture.root.join("bin").join(format!("yt-dlp{}", std::env::consts::EXE_SUFFIX));
            fs::remove_file(&program).unwrap();
            fs::copy(env!("CARGO_BIN_EXE_ldm-fake-yt-dlp"), &program).unwrap();
            let time = SystemTime::now() - Duration::from_secs(text.len() as u64 + u64::from(is_ready) * 60);
            File::options().write(true).open(&program).unwrap().set_modified(time).unwrap();
            let tools = fixture.engine.media_tools().await;
            assert_eq!((tools.is_ready, tools.tools[0].note.as_deref()), (is_ready, Some(note)));
            assert_eq!(
                (tools.tools[0].origin, tools.tools[0].version.as_deref()),
                (ToolOrigin::System, Some(text))
            );
            assert!(tools.download_size > 0);
        }
    });
}

#[test]
fn renewed_once_a_day() {
    run(async {
        let releases = Releases::new().await;
        releases.publish("yt-dlp", "2026.12.12");
        let fixture = without_yt_dlp(&releases).await;
        fixture.engine.install_media_tools().await.unwrap();
        installed(&fixture.engine).await;
        releases.publish("yt-dlp", "2027.01.15");
        let folder = fixture.root.join("state/tools");
        let hits = releases.server.hits().len();
        let long = fixture.add(video(&[("parts", "1:3000000"), ("rate", "1500000")])).await;
        fixture.progress(long, 50_000).await;
        assert_eq!(releases.server.hits().len(), hits, "not again on the same day");

        let yesterday = SystemTime::now() - Duration::from_secs(25 * 60 * 60);
        File::options().write(true).open(folder.join("checked")).unwrap().set_modified(yesterday).unwrap();
        fixture
            .settings(|patch| {
                patch.media =
                    Some(ldm_engine::types::MediaSettings { update_tools: false, ..Default::default() })
            })
            .await;
        fixture.engine.inspect_media(&video(&[]), vec![]).await.unwrap();
        assert_eq!(releases.server.hits().len(), hits, "not if nobody wants it");
        fixture.settings(|patch| patch.media = Some(Default::default())).await;
        fixture.engine.inspect_media(&video(&[]), vec![]).await.unwrap();
        eventually("the new version", || folder.join("yt-dlp-2027.01.15").exists()).await;
        // Somebody works with the old one.
        assert_eq!(fixture.get(long).state, DownloadState::Downloading);
        assert!(folder.join("yt-dlp-2026.12.12").exists());
        fixture.completed(long).await;
        assert_eq!(fixture.engine.media_tools().await.tools[0].version.as_deref(), Some("2027.01.15"));
    });
}

#[test]
fn a_newer_version_cures_a_site() {
    run(async {
        let releases = Releases::new().await;
        releases.publish("yt-dlp", "2026.12.12");
        let fixture = without_yt_dlp(&releases).await;
        fixture.engine.install_media_tools().await.unwrap();
        installed(&fixture.engine).await;
        releases.publish("nightly", "2026.12.22.232701");
        let id = fixture.add(video(&[("outdated", "2026.12.12")])).await;
        fixture.completed(id).await;
        let tools = fixture.engine.media_tools().await;
        assert_eq!(tools.tools[0].version.as_deref(), Some("2026.12.22.232701"));

        // If that does not help either, nobody tries again soon.
        let hits = releases.server.hits().len();
        let id = fixture.add(video(&[("outdated", "2026.12.22.232701")])).await;
        let error = fixture.failed(id).await;
        assert_eq!(
            error,
            "yt-dlp does not understand this site at the moment. A new version usually helps within days"
        );
        assert_eq!(releases.server.hits().len(), hits);
    });
}

/// As on Android: the app has a command, and a folder for newer copies of yt-dlp.
#[test]
fn brought_along_by_an_app() {
    run(async {
        let releases = Releases::new().await;
        let root = new_root();
        install_fakes(&root.join("bin"), &["yt-dlp", "ffmpeg", "qjs"]);
        let shipped = root.join("yt-dlp.zip");
        fs::write(&shipped, "shipped").unwrap();
        let program = |name: &str| root.join("bin").join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        let bundled = Bundled {
            command: vec![program("yt-dlp").into(), "{yt-dlp}".into()],
            environment: vec![("PYTHONHOME".into(), "/data/python".into())],
            yt_dlp: Some(shipped.clone()),
            updates: Some(root.join("updates")),
            ffmpeg: Some(program("ffmpeg")),
            js_runtime: Some(format!("quickjs:{}", program("qjs").display())),
        };
        fs::write(root.join("bin/version"), "2026.12.12").unwrap();
        let open = async || {
            let options = Options { bundled: Some(bundled.clone()), ..with(&releases, &root) };
            Engine::open(config(&root, options)).await.unwrap()
        };
        let fixture = Fixture { engine: open().await, root: root.clone() };
        let tools = fixture.engine.media_tools().await;
        assert!(tools.is_supported && tools.is_ready);
        assert!(tools.tools.iter().all(|tool| tool.origin == ToolOrigin::Bundled));
        let id = fixture.add(video(&[])).await;
        fixture.completed(id).await;
        let first = |call: &Call| call.0["arguments"][0].as_str().unwrap().to_owned();
        assert_eq!(first(&fixture.calls()[0]), shipped.to_str().unwrap());
        assert_eq!(fixture.calls()[0].variable("PYTHONHOME"), Some("/data/python"));

        let newer = root.join("newer");
        fs::write(&newer, "newer").unwrap();
        releases.publish_file("yt-dlp", "2027.01.15", "yt-dlp", &newer);
        fixture.engine.install_media_tools().await.unwrap();
        let tools = installed(&fixture.engine).await;
        assert_eq!((tools.error, tools.tools[0].version.as_deref()), (None, Some("2027.01.15")));
        let id = fixture.add(video(&[("n", "2")])).await;
        fixture.completed(id).await;
        let copy = first(fixture.calls().last().unwrap());
        assert_eq!(Path::new(&copy), root.join("updates/yt-dlp-2027.01.15"));
        assert_eq!(fs::read_to_string(copy).unwrap(), "newer");
        let tools = fixture.engine.remove_media_tools().await.unwrap();
        assert_eq!(tools.tools[0].version.as_deref(), Some("2026.12.12"));
    });
}

/// For want of memory, for example, or while the system renews it.
#[cfg(unix)]
#[test]
fn a_program_that_did_not_start_once_is_asked_again() {
    use std::os::unix::fs::PermissionsExt;

    run(async {
        let fixture = Fixture::with(|options| {
            let folder = &options.search[0];
            let program = folder.join("yt-dlp");
            fs::remove_file(&program).unwrap();
            let script = format!("#!/bin/sh\n[ -e '{}/works' ] && echo 9999.01.01\n", folder.display());
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        })
        .await;
        assert!(!fixture.engine.media_tools().await.is_ready);
        fs::write(fixture.root.join("bin/works"), "").unwrap();
        let start = std::time::Instant::now();
        while !fixture.engine.media_tools().await.is_ready {
            assert!(start.elapsed() < Duration::from_secs(20), "missing until the engine is started again");
            sleep(Duration::from_millis(50)).await;
        }
    });
}
