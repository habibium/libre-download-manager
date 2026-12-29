//! The real yt-dlp and FFmpeg, as far as they are installed, with a server on this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use ldm_engine::types::{DownloadState, EngineEvent, MediaFormat, MediaRequest};
use ldm_engine::{Engine, Error};
use ldm_media::Options;
use ldm_testserver::{Body, Resource, TestServer};

use crate::support::*;

/// `None`, and thus a test that does nothing, if a program is missing.
async fn open() -> Option<(Fixture, TestServer)> {
    let root = new_root();
    fs::create_dir(root.join("downloads")).unwrap();
    let options = Options { search: Options::default().search, ..options(&root) };
    let engine = Engine::open(config(&root, options)).await.unwrap();
    let tools = engine.media_tools().await;
    if !tools.is_ready || tools.tools[1].version.is_none() || run_program("ffprobe", &["-version"]).is_none()
    {
        eprintln!("skipped, because yt-dlp or FFmpeg is missing");
        return None;
    }
    Some((Fixture { engine, root }, TestServer::start().await))
}

fn run_program(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Twelve seconds of a test picture with a tone.
fn make_clip(folder: &Path) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let clip = folder.join("clip.mp4");
    let picture = "testsrc2=s=640x360:r=30:d=12";
    #[rustfmt::skip]
    let arguments = [
        "-v", "error", "-f", "lavfi", "-i", picture, "-f", "lavfi", "-i", "sine=440:d=12",
        "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-g", "30", "-b:v", "1500k", "-c:a", "aac", "-shortest", "-movflags", "+faststart",
        clip.to_str().unwrap(),
    ];
    run_program("ffmpeg", &arguments).expect("FFmpeg makes the clip");
    clip
}

fn ffmpeg(arguments: &[&str]) {
    run_program("ffmpeg", &[&["-v", "error"], arguments].concat()).expect("FFmpeg does its work");
}

fn mount(server: &TestServer, path: &str, content: Vec<u8>, kind: &str) -> ldm_testserver::Handle {
    server
        .mount(path, Resource { body: Body::Bytes(content.into()), ..Resource::html("") }.content_type(kind))
}

fn mount_folder(server: &TestServer, folder: &Path) {
    for name in files_in(folder) {
        let kind = match name.rsplit('.').next() {
            Some("m3u8") => "application/vnd.apple.mpegurl",
            Some("vtt") => "text/vtt",
            _ => "video/mp2t",
        };
        mount(server, &format!("/hls/{name}"), fs::read(folder.join(&name)).unwrap(), kind);
    }
}

/// Codecs of the file and its length in seconds. Fails if it cannot be played from end to end.
fn probe(file: &Path) -> (Vec<String>, f64) {
    let file = file.to_str().unwrap();
    let decoded =
        Command::new("ffmpeg").args(["-v", "error", "-i", file, "-f", "null", "-"]).output().unwrap();
    let complaints = String::from_utf8_lossy(&decoded.stderr);
    assert!(complaints.is_empty(), "{}", complaints.chars().take(500).collect::<String>());
    let show = ["-v", "error", "-of", "csv=p=0", "-show_entries"];
    let codecs = run_program("ffprobe", &[&show[..], &["stream=codec_name", file]].concat()).unwrap();
    let length = run_program("ffprobe", &[&show[..], &["format=duration", file]].concat()).unwrap();
    (codecs.split_whitespace().map(str::to_owned).collect(), length.trim().parse().unwrap())
}

#[test]
fn a_plain_file() {
    run(async {
        let Some((fixture, server)) = open().await else { return };
        let clip = fs::read(make_clip(&fixture.root.join("source"))).unwrap();
        let size = clip.len() as u64;
        let file = mount(&server, "/clip.mp4", clip.clone(), "video/mp4");
        let preview = fixture.engine.inspect_media(&file.url(), Vec::new()).await.unwrap();
        assert_eq!((preview.title.as_str(), preview.is_live, preview.qualities.len()), ("clip", false, 1));

        file.update(|resource| resource.throttle = 500_000);
        // Fields and variables, if yt-dlp got to read it.
        let folder = fixture.root.join("100% %(id)s $HOME ~");
        let id = fixture.request(file.url(), |request| request.directory = Some(folder.clone())).await;
        fixture.progress(id, 400_000).await;
        let paused = fixture.engine.pause(id).await.unwrap();
        assert_eq!((paused.state, paused.total), (DownloadState::Paused, Some(size)));
        assert!(paused.downloaded >= 400_000 && paused.downloaded < size);
        file.update(|resource| resource.throttle = 0);
        fixture.engine.resume(id).await.unwrap();
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == clip);
        assert_eq!((info.filename.as_str(), info.downloaded), ("clip.mp4", size));
        assert!(file.hits().iter().any(|hit| hit.range().is_some_and(|(start, _)| start >= 300_000)));
        assert_eq!(files_in(&folder), ["clip.mp4"]);
    });
}

#[test]
fn a_stream_in_pieces() {
    run(async {
        let Some((fixture, server)) = open().await else { return };
        let folder = fixture.root.join("source");
        let clip = make_clip(&folder);
        let (clip, hls) = (clip.to_str().unwrap(), folder.join("hls"));
        fs::create_dir(&hls).unwrap();
        for (kind, name) in [("0:v", "picture"), ("0:a", "sound")] {
            let playlist = hls.join(format!("{name}.m3u8"));
            #[rustfmt::skip]
            ffmpeg(&["-i", clip, "-map", kind, "-c", "copy", "-f", "hls", "-hls_time", "1", "-hls_list_size", "0",
                playlist.to_str().unwrap()]);
        }
        fs::write(hls.join("words.vtt"), "WEBVTT\n\n00:01.000 --> 00:03.000\nHello\n").unwrap();
        let words = "#EXTM3U\n#EXT-X-TARGETDURATION:12\n#EXTINF:12,\nwords.vtt\n#EXT-X-ENDLIST\n";
        fs::write(hls.join("words.m3u8"), words).unwrap();
        let master = "#EXTM3U\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"English\",LANGUAGE=\"en\",DEFAULT=YES,URI=\"sound.m3u8\"\n\
            #EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"English\",LANGUAGE=\"en\",URI=\"words.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1700000,RESOLUTION=640x360,CODECS=\"avc1.42c01e,mp4a.40.2\",AUDIO=\"a\",SUBTITLES=\"s\",FRAME-RATE=30\n\
            picture.m3u8\n";
        fs::write(hls.join("film.m3u8"), master).unwrap();
        mount_folder(&server, &hls);
        let url = server.url("/hls/film.m3u8");
        let preview = fixture.engine.inspect_media(&url, Vec::new()).await.unwrap();
        assert_eq!(preview.qualities.iter().map(|quality| quality.height).collect::<Vec<_>>(), [360]);
        assert_eq!(preview.subtitles.iter().map(|words| words.language.as_str()).collect::<Vec<_>>(), ["en"]);
        assert!(preview.qualities[0].size.is_some_and(|size| (1_000_000..5_000_000).contains(&size)));

        let (_, mut events) = fixture.engine.subscribe();
        let id = fixture
            .request(url, |request| {
                request.speed_limit = 900_000;
                request.media =
                    Some(MediaRequest { subtitles: vec!["en".into()], ..MediaRequest::default() });
            })
            .await;
        fixture.progress(id, 500_000).await;
        fixture.engine.pause(id).await.unwrap();
        fixture.engine.set_speed_limit(id, 0).await.unwrap();
        fixture.engine.resume(id).await.unwrap();
        let info = fixture.completed(id).await;
        let (mut codecs, length) = probe(&info.path());
        codecs.sort();
        assert_eq!(codecs, ["aac", "h264", "mov_text"]);
        assert!((11.8..12.5).contains(&length), "{length}");
        assert_eq!(fixture.engine.details(id).unwrap().media.unwrap().quality, "360p · H.264");
        assert_eq!(fixture.files(), [info.filename]);
        let mut last = 0.0;
        while let Ok(event) = events.try_recv() {
            if let EngineEvent::Updated(info) = event
                && let Some(fraction) = info.fraction()
            {
                assert!(fraction >= last - 0.001, "{fraction} after {last}");
                last = fraction;
            }
        }
    });
}

#[test]
fn only_the_sound() {
    run(async {
        let Some((fixture, server)) = open().await else { return };
        let clip = fs::read(make_clip(&fixture.root.join("source"))).unwrap();
        let file = mount(&server, "/clip.mp4", clip, "video/mp4");
        for (format, name, codec) in
            [(MediaFormat::Mp3, "clip.mp3", "mp3"), (MediaFormat::Audio, "clip.m4a", "aac")]
        {
            let id = fixture.request(file.url(), |request| request.media = Some(media(format))).await;
            let info = fixture.completed(id).await;
            assert_eq!(info.filename, name);
            let (codecs, length) = probe(&info.path());
            assert_eq!(codecs, [codec]);
            assert!((11.8..12.5).contains(&length), "{length}");
        }
    });
}

#[test]
fn a_live_stream() {
    run(async {
        let Some((fixture, server)) = open().await else { return };
        let folder = fixture.root.join("source");
        let clip = make_clip(&folder);
        let hls = folder.join("hls");
        fs::create_dir(&hls).unwrap();
        #[rustfmt::skip]
        ffmpeg(&["-i", clip.to_str().unwrap(), "-c", "copy", "-f", "hls", "-hls_time", "1", "-hls_list_size", "0",
            hls.join("live.m3u8").to_str().unwrap()]);
        mount_folder(&server, &hls);
        let start = Instant::now();
        // The last three seconds of a clip that is broadcast again and again.
        let playlist =
            Resource::html("").content_type("application/vnd.apple.mpegurl").hook(move |_, resource| {
                let now = start.elapsed().as_secs() + 3;
                let mut text =
                    format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{}\n", now - 3);
                for index in now - 3..now {
                    let gap = if index % 12 == 0 && index > 0 { "#EXT-X-DISCONTINUITY\n" } else { "" };
                    text += &format!("{gap}#EXTINF:1.0,\nlive{}.ts\n", index % 12);
                }
                resource.body = Body::Bytes(text.into_bytes().into());
            });
        server.mount("/hls/now.m3u8", playlist);
        let id = fixture.add(server.url("/hls/now.m3u8")).await;
        let info = fixture.progress(id, 300_000).await;
        assert_eq!((info.state, info.total, info.resumable), (DownloadState::Downloading, None, Some(false)));
        tokio::time::sleep(Duration::from_secs(3)).await;
        let info = fixture.engine.pause(id).await.unwrap();
        assert_eq!(info.state, DownloadState::Completed, "{info:#?}");
        let (codecs, length) = probe(&info.path());
        assert_eq!(codecs.len(), 2);
        assert!((3.0..30.0).contains(&length), "{length}");
        assert_eq!(fixture.files(), [info.filename]);
    });
}

#[test]
fn a_site_that_wants_a_login() {
    run(async {
        let Some((fixture, server)) = open().await else { return };
        let clip = fs::read(make_clip(&fixture.root.join("source"))).unwrap();
        let file = mount(&server, "/clip.mp4", clip, "video/mp4");
        file.update(|resource| *resource = resource.clone().require("Cookie", "session=topsecret"));
        let error = fixture.engine.inspect_media(&file.url(), Vec::new()).await.unwrap_err();
        assert!(matches!(error, Error::NeedsLogin(_)), "{error:?}");
        let cookies = || {
            let mut cookie = cookie("session", "topsecret");
            cookie.domain = "127.0.0.1".into();
            vec![cookie]
        };
        assert_eq!(fixture.engine.inspect_media(&file.url(), cookies()).await.unwrap().title, "clip");
        let id = fixture
            .request(file.url(), |request| {
                request.media = Some(MediaRequest { cookies: cookies(), ..MediaRequest::default() });
            })
            .await;
        fixture.completed(id).await;
        assert!(files_in(&fixture.root.join("state/media")).iter().all(|name| name == "cache"));
    });
}

#[test]
fn pages_without_a_video() {
    run(async {
        let Some((fixture, server)) = open().await else { return };
        let page =
            server.mount("/page", Resource::html("<!doctype html><title>Words</title><p>Nothing here"));
        let error = fixture.engine.inspect_media(&page.url(), Vec::new()).await.unwrap_err();
        assert!(matches!(error, Error::NoMedia(_)), "{error:?}");
        let error = fixture.engine.inspect_media(&server.url("/missing"), Vec::new()).await.unwrap_err();
        assert!(
            matches!(&error, Error::Rejected(message) if message == "there is nothing at this address"),
            "{error:?}"
        );
        page.update(|resource| *resource = resource.clone().fail(503, u32::MAX));
        let error = fixture.engine.inspect_media(&page.url(), Vec::new()).await.unwrap_err();
        assert!(
            matches!(&error, Error::Rejected(message) if message == "the site does not answer"),
            "{error:?}"
        );
    });
}

/// yt-dlp repeats the title of a feed on its output, with a line of its own that looks like a message.
#[test]
fn a_title_with_a_message_in_it() {
    run(async {
        let Some((fixture, server)) = open().await else { return };
        let feed = format!(
            "<?xml version='1.0'?><rss version='2.0'><channel><title>Course\n[download] Sleeping nan seconds ...\n\
             </title><item><title>One</title><link>{}</link></item></channel></rss>",
            server.url("/missing.mp4")
        );
        let feed = mount(&server, "/feed.xml", feed.into_bytes(), "application/rss+xml");
        let id = fixture.add(feed.url()).await;
        fixture.failed(id).await;
    });
}
