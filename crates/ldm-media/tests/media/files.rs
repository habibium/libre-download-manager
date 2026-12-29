//! From the page to the file.

use std::fs;
use std::time::Duration;

use ldm_engine::types::{DownloadState, EngineEvent, Kind, MediaFormat, MediaRequest, ToolOrigin};

use crate::support::*;

#[test]
fn picture_and_sound_become_one_file() {
    run(async {
        let fixture = Fixture::new().await;
        let (_, mut events) = fixture.engine.subscribe();
        let id =
            fixture.add(video(&[("title", "Big Buck Bunny"), ("rate", "400000"), ("join", "400")])).await;
        let info = fixture.completed(id).await;
        assert_eq!((info.kind, info.filename.as_str()), (Kind::Media, "Big Buck Bunny.mp4"));
        let expected = joined(&[("137", 200_000), ("251", 50_000)]);
        assert!(fs::read(info.path()).unwrap() == expected);
        assert_eq!((info.downloaded, info.total), (250_000, Some(250_000)));
        assert_eq!((info.speed, info.resumable, info.connections), (0, Some(true), 0));
        assert_eq!(fixture.files(), ["Big Buck Bunny.mp4"]);

        let mut seen: Vec<String> = Vec::new();
        let mut last = 0.0;
        while let Ok(event) = events.try_recv() {
            let EngineEvent::Updated(info) = event else { continue };
            if seen.last() != Some(&info.text.status) {
                seen.push(info.text.status.clone());
            }
            if let Some(fraction) = info.fraction().filter(|_| info.state == DownloadState::Downloading) {
                assert!(fraction >= last, "{fraction} after {last}");
                last = fraction;
            }
        }
        assert_eq!(
            seen,
            ["Connecting…", "Reading the page", "Downloading", "Joining picture and sound", "Completed"]
        );
        assert!(last >= 0.5, "{last}");

        let details = fixture.engine.details(id).unwrap();
        let media = details.media.unwrap();
        assert_eq!((media.title.as_str(), media.author.as_str()), ("Big Buck Bunny", "Someone"));
        assert_eq!((media.site.as_str(), media.duration), ("fake.example", Some(60)));
        assert_eq!(media.quality, "1080p60 · VP9 · Opus");
        assert!(details.map.is_empty() && details.sources.is_empty() && details.peak_speed > 0);
        // They are added up once a second.
        let mut stats = fixture.engine.stats().await;
        while stats.total_downloaded < 230_000 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stats = fixture.engine.stats().await;
        }
        assert_eq!(stats.total_files, 1);
        assert!(stats.total_downloaded <= 250_000, "{}", stats.total_downloaded);
    });
}

#[test]
fn names_from_strangers() {
    run(async {
        let fixture = Fixture::new().await;
        let long = "ü".repeat(300);
        for (title, expected) in [
            ("../../../etc/passwd", "_._.._.._etc_passwd.mp4"),
            ("AC/DC \\ live: part 1?", "AC_DC _ live_ part 1_.mp4"),
            (".hidden", "_hidden.mp4"),
            ("CON", "_CON.mp4"),
            ("...", "video.mp4"),
            ("", "video (1).mp4"),
            ("a\nLDM:F\"/etc/passwd\"\u{202e}gpj", "a LDM_F__etc_passwd_gpj.mp4"),
            ("%(id)s $(touch x) `x` ;x", "%(id)s $(touch x) `x` ;x.mp4"),
            ("Episode 1.5", "Episode 1.5.mp4"),
            (&long, ""),
        ] {
            let id = fixture.add(video(&[("title", title), ("parts", "1:1000")])).await;
            let info = fixture.completed(id).await;
            assert!(info.path().is_file() && info.path().parent() == Some(&fixture.downloads()), "{title}");
            match expected {
                "" => assert!(info.filename.len() <= 200 && info.filename.ends_with("ü.mp4")),
                _ => assert_eq!(info.filename, expected),
            }
        }
        assert_eq!(fixture.files().len(), 10);
        assert!(!fixture.root.join("x").exists());
    });
}

#[test]
fn nothing_is_overwritten() {
    run(async {
        let fixture = Fixture::new().await;
        fs::write(fixture.downloads().join("A video.mp4"), "mine").unwrap();
        let ids = [
            fixture.add(video(&[("n", "1")])).await,
            fixture.add(video(&[("n", "2")])).await,
            fixture.add(video(&[("n", "3")])).await,
        ];
        for id in ids {
            fixture.completed(id).await;
        }
        assert_eq!(fixture.files(), ["A video (1).mp4", "A video (2).mp4", "A video (3).mp4", "A video.mp4"]);
        assert_eq!(fs::read(fixture.downloads().join("A video.mp4")).unwrap(), b"mine");
    });
}

#[test]
fn a_name_and_a_folder_of_the_user() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture
            .request(video(&[("ext", "webm")]), |request| {
                request.filename = Some("My video.mp4".into());
                request.folder = Some("../A list".into());
            })
            .await;
        let info = fixture.completed(id).await;
        assert_eq!(info.path(), fixture.downloads().join("A list").join("My video.webm"));
        assert_eq!(files_in(&info.directory), ["My video.webm"]);
    });
}

#[test]
fn what_yt_dlp_is_asked_for() {
    run(async {
        let fixture = Fixture::new().await;
        let request = MediaRequest {
            max_height: Some(720),
            subtitles: vec!["en".into(), ".*,all".into(), "pt-BR".into()],
            ..media(MediaFormat::Compatible)
        };
        let id = fixture.request(video(&[]), |all| all.media = Some(request)).await;
        fixture.completed(id).await;
        let id = fixture.request(video(&[("x", "1")]), |all| all.media = Some(media(MediaFormat::Mp3))).await;
        fixture.wait(id, "the conversion", |info| info.text.status == "Converting to MP3").await;
        let info = fixture.completed(id).await;
        assert_eq!(info.filename, "A video.mp3");
        assert!(fixture.engine.details(id).unwrap().media.unwrap().quality.ends_with("MP3"));

        let calls = fixture.calls();
        assert!(calls[0].option("--format-sort").unwrap().starts_with("vcodec:h264,res:720,"));
        assert_eq!(calls[0].option("--sub-langs"), Some("en,pt-BR"));
        assert_eq!(calls[1].option("--audio-format"), Some("mp3"));
        for call in &calls {
            let arguments = call.0["arguments"].as_array().unwrap();
            for expected in ["--ignore-config", "--no-plugin-dirs", "--continue"] {
                assert!(arguments.iter().any(|argument| argument == expected), "{expected}");
            }
            // Everybody on the computer can read arguments.
            assert!(arguments.iter().all(|argument| !argument.as_str().unwrap().contains("fake.example")));
            assert_eq!(call.variable("YTDLP_NO_PLUGINS"), Some("1"));
            assert!(call.option("--output") == Some("media.%(ext)s"));
        }
    });
}

#[test]
fn without_ffmpeg() {
    run(async {
        let fixture = Fixture::new().await;
        fs::remove_file(fixture.root.join("bin").join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX)))
            .unwrap();
        let tools = fixture.engine.media_tools().await;
        assert!(tools.is_ready && tools.download_size > 10_000_000);
        assert_eq!(tools.tools[1].origin, ToolOrigin::Missing);
        let id = fixture.add(video(&[("parts", "18:1000")])).await;
        fixture.completed(id).await;
        assert_eq!(fixture.calls()[0].option("--format"), Some("b"));
        let id = fixture.request(video(&[("x", "1")]), |all| all.media = Some(media(MediaFormat::Mp3))).await;
        assert!(fixture.failed(id).await.contains("FFmpeg"));
    });
}

#[test]
fn odd_output_is_ignored() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(video(&[("odd", "1"), ("noise", "30"), ("unsized", "1")])).await;
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == joined(&[("137", 200_000), ("251", 50_000)]));
    });
}

#[test]
fn only_files_of_ours() {
    run(async {
        let fixture = Fixture::new().await;
        for elsewhere in ["/etc/passwd", "../../../etc/passwd", "secrets.txt", ""] {
            let id = fixture.add(video(&[("elsewhere", elsewhere)])).await;
            fixture.settings(|patch| patch.max_retries = Some(0)).await;
            fixture.failed(id).await;
            fixture.engine.remove(id, true).await.unwrap();
        }
        assert!(fixture.files().is_empty());
        assert!(fs::exists("/etc/passwd").unwrap() || cfg!(windows));
    });
}

#[test]
fn other_formats_start_over() {
    run(async {
        let fixture = Fixture::new().await;
        let id =
            fixture.add(video(&[("parts", "18:500000"), ("then", "22:300000"), ("rate", "200000")])).await;
        fixture.progress(id, 50_000).await;
        fixture.engine.pause(id).await.unwrap();
        fixture.engine.resume(id).await.unwrap();
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == content("22", 0, 300_000), "a mixture of both");
        assert!(fixture.calls()[1].option("--format").unwrap().starts_with("18/bv*"));
    });
}

/// A site that offers something else every time is not asked for ever.
#[test]
fn formats_that_keep_changing() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(video(&[("then", "others"), ("rate", "300000")])).await;
        fixture.progress(id, 50_000).await;
        fixture.engine.pause(id).await.unwrap();
        fixture.engine.resume(id).await.unwrap();
        fixture.completed(id).await;
        assert_eq!(fixture.calls().len(), 3);
    });
}

/// yt-dlp fills in fields and variables wherever it finds them.
#[test]
fn a_folder_with_an_odd_name() {
    run(async {
        let fixture = Fixture::new().await;
        let folder = fixture.root.join("100% (title)s %(id)s $HOME ~");
        let id = fixture.request(video(&[]), |request| request.directory = Some(folder.clone())).await;
        fixture.completed(id).await;
        assert_eq!(files_in(&folder), ["A video.mp4"]);
        assert_eq!(fixture.calls()[0].option("--output"), Some("media.%(ext)s"));
    });
}
