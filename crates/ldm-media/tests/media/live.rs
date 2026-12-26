//! Streams that have no end of their own.

use std::fs;

use ldm_engine::types::{DownloadState, MediaRequest, ProxyMode, ProxySettings};

use crate::support::*;

#[test]
fn until_it_ends() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(video(&[("live", "1"), ("ends", "60"), ("parts", "95:1")])).await;
        let info = fixture.progress(id, 20_000).await;
        assert_eq!((info.state, info.total, info.resumable), (DownloadState::Downloading, None, Some(false)));
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == content("live", 0, 60_000));
        assert_eq!((info.downloaded, info.total), (60_000, Some(60_000)));
    });
}

#[test]
fn until_the_user_has_enough() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(video(&[("live", "1"), ("parts", "95:1"), ("title", "On air")])).await;
        fixture.progress(id, 20_000).await;
        let info = fixture.engine.pause(id).await.unwrap();
        assert_eq!((info.state, info.filename.as_str()), (DownloadState::Completed, "On air.mp4"));
        let recorded = fs::read(info.path()).unwrap();
        // Where nobody can ask a program to end, FFmpeg makes the file.
        let recorded = recorded.strip_prefix(b"repaired:").unwrap_or(&recorded);
        assert!(recorded.len() >= 20_000 && recorded == content("live", 0, recorded.len() as u64));
        assert_eq!(fixture.files(), ["On air.mp4"]);

        let id = fixture.add(video(&[("live", "1"), ("parts", "95:1"), ("n", "2")])).await;
        fixture.progress(id, 5000).await;
        fixture.engine.cancel(id).await.unwrap();
        assert_eq!(fixture.files(), ["On air.mp4"]);
    });
}

#[test]
fn a_recording_survives() {
    run(async {
        let mut fixture = Fixture::new().await;
        let id = fixture.add(video(&[("live", "1"), ("parts", "95:1")])).await;
        fixture.progress(id, 20_000).await;
        fixture.restart().await;
        let info = fixture.get(id);
        assert_eq!(info.state, DownloadState::Completed, "{info:#?}");

        // As after a crash: yt-dlp is dead, and the data still there.
        let id = fixture.add(video(&[("live", "1"), ("parts", "95:1"), ("title", "Cut off")])).await;
        fixture.progress(id, 20_000).await;
        let state = fixture.root.join(format!("state/downloads/{id}.json"));
        eventually("the state", || {
            let saved = fs::read_to_string(&state).unwrap_or_default();
            saved.contains("\"is_live\":true") && !saved.contains("\"downloaded\":0")
        })
        .await;
        let (record, folder) = (fs::read(&state).unwrap(), fixture.files());
        let folder = folder.iter().find(|name| name.starts_with(".video")).unwrap().clone();
        let copy = fixture.root.join("copy");
        fs::create_dir(&copy).unwrap();
        fs::copy(fixture.downloads().join(&folder).join("media.mp4.part"), copy.join("media.mp4.part"))
            .unwrap();
        fixture.engine.cancel(id).await.unwrap();
        fixture.engine.shutdown().await;
        fs::write(&state, record).unwrap();
        fs::rename(copy, fixture.downloads().join(&folder)).unwrap();
        fixture.restart().await;
        let info = fixture.completed(id).await;
        assert_eq!(info.filename, "Cut off.mp4");
        assert!(fs::read(info.path()).unwrap().starts_with(b"repaired:"));
        assert!(!fixture.downloads().join(folder).exists());
    });
}

#[test]
fn what_ffmpeg_cannot_repair_is_kept_as_it_is() {
    run(async {
        let fixture = Fixture::with(|options| {
            options.patience.loading = std::time::Duration::from_secs(1);
        })
        .await;
        let id = fixture.add(video(&[("live", "broken"), ("parts", "95:1"), ("die", "1")])).await;
        fixture.progress(id, 5000).await;
        // The program is killed by somebody else.
        kill(fixture.calls()[0].pid());
        let info = fixture.completed(id).await;
        assert!(info.filename.ends_with(".ts"), "{}", info.filename);
        assert!(fs::read(info.path()).unwrap().starts_with(b"broken"));
    });
}

fn kill(pid: u32) {
    #[cfg(unix)]
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(pid as i32).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    #[cfg(windows)]
    assert!(
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .status()
            .unwrap()
            .success()
    );
}

/// FFmpeg would get the cookies as arguments, or go around the proxy.
#[test]
fn not_with_secrets() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture
            .request(video(&[("live", "1"), ("needs", "login")]), |request| {
                let cookies = vec![cookie("a", "b")];
                request.media = Some(MediaRequest { cookies, ..MediaRequest::default() });
            })
            .await;
        assert_eq!(fixture.failed(id).await, "live streams that need a login cannot be recorded");
        let proxy = ProxySettings { mode: ProxyMode::Manual, url: "socks5://p:1".into(), bypass: vec![] };
        fixture.settings(|patch| patch.proxy = Some(proxy)).await;
        let id = fixture.add(video(&[("live", "1")])).await;
        assert_eq!(fixture.failed(id).await, "live streams cannot be recorded through this kind of proxy");
    });
}
