//! What a page offers.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ldm_engine::Error;
use ldm_testserver::{Resource, TestServer};
use serde_json::json;
use tokio::time::timeout;

use crate::support::*;

#[test]
fn a_page_with_a_video() {
    run(async {
        let fixture = Fixture::new().await;
        let server = TestServer::start().await;
        let picture = [&[0xff, 0xd8, 0xff, 0xe0][..], &[7; 1000]].concat();
        let page =
            |body: Vec<u8>| Resource { body: ldm_testserver::Body::Bytes(body.into()), ..Resource::html("") };
        let good = server.mount("/good.jpg", page(picture.clone()));
        let huge = server.mount("/huge.jpg", page([picture.clone(), vec![7; 600_000]].concat()));
        let text = server.mount("/text.jpg", Resource::html("<p>no"));
        let thumbnails = json!([
            { "url": huge.url(), "width": 640 }, { "url": text.url(), "width": 650 },
            { "url": good.url(), "width": 700 },
        ]);
        let page = json!({
            "title": "A film", "extractor_key": "Vimeo", "thumbnails": thumbnails,
            "formats": [{ "format_id": "1", "height": 720, "width": 1280, "vcodec": "h264", "acodec": "aac", "filesize": 5 }],
        });
        // The page of this one is in the same network as its picture.
        let local = |page: &serde_json::Value| {
            video(&[("json", &page.to_string())]).replace("fake.example", "192.168.1.9")
        };
        let preview = fixture.engine.inspect_media(&local(&page), Vec::new()).await.unwrap();
        assert_eq!((preview.title.as_str(), preview.site.as_str()), ("A film", "Vimeo"));
        assert_eq!((preview.qualities.len(), preview.qualities[0].height), (1, 720));
        assert!(preview.thumbnail.unwrap().starts_with("/9j/4AcHBwcH"));
        assert_eq!((huge.hits().len(), text.hits().len(), good.hits().len()), (1, 1, 1));

        // Somebody on the internet must not reach into it.
        let preview =
            fixture.engine.inspect_media(&video(&[("json", &page.to_string())]), Vec::new()).await.unwrap();
        assert_eq!((preview.thumbnail, good.hits().len()), (None, 1));
    });
}

#[test]
fn the_right_kind_of_error() {
    run(async {
        let fixture = Fixture::new().await;
        let inspect = |wishes: &[(&str, &str)]| {
            let (engine, url) = (fixture.engine.clone(), video(wishes));
            async move { engine.inspect_media(&url, vec![cookie("a", "topsecret")]).await }
        };
        let error = inspect(&[("error", "Unsupported URL: https://fake.example/")]).await.unwrap_err();
        assert!(
            matches!(&error, Error::NoMedia(message) if message == "there is no video on this page"),
            "{error:?}"
        );
        let error =
            inspect(&[("error", "[x] 1: Private video. Sign in if you've been granted access")]).await;
        assert!(matches!(error, Err(Error::NeedsLogin(_))), "{error:?}");
        let error = inspect(&[("error", "[x] 1: Premieres in 5 hours")]).await.unwrap_err();
        assert!(
            matches!(&error, Error::Rejected(message) if message.ends_with("It begins in 5 hours")),
            "{error:?}"
        );
        let error = inspect(&[("json", "{\"_type\":\"playlist\",\"entries\":[]}")]).await;
        assert!(matches!(error, Err(Error::NoMedia(_))), "{error:?}");
        let error = inspect(&[
            ("outdated", "9999.01.01"),
            ("error", "[x] 1: No video formats found!; please report this issue on"),
        ])
        .await;
        assert!(
            matches!(&error, Err(Error::Rejected(message)) if message.contains("newer version")),
            "{error:?}"
        );
        assert!(matches!(
            fixture.engine.inspect_media("file:///etc/passwd", Vec::new()).await,
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            fixture.engine.inspect_media("ytsearch:x", Vec::new()).await,
            Err(Error::Invalid(_))
        ));

        let before = fixture.calls().len();
        assert_eq!(inspect(&[("needs", "login")]).await.unwrap().title, "A video");
        let cookies: Vec<bool> =
            fixture.calls()[before..].iter().map(|call| call.cookies().is_some()).collect();
        assert_eq!(cookies, [false, true]);
    });
}

#[test]
fn nobody_waits_for_the_answer_any_more() {
    run(async {
        let fixture = Fixture::new().await;
        let url = video(&[("hang", "page"), ("child", "1")]);
        let search = fixture.engine.inspect_media(&url, Vec::new());
        assert!(timeout(Duration::from_secs(1), search).await.is_err());
        let temporary = PathBuf::from(fixture.calls()[0].variable("TMPDIR").unwrap());
        assert!(temporary.starts_with(fixture.root.join("state/media")));
        let pids: Vec<u32> = fixture.calls().iter().map(Call::pid).chain(fixture.children()).collect();
        assert_eq!(pids.len(), 2);
        eventually("the end of all processes", || pids.iter().all(|pid| !is_alive(*pid))).await;
        eventually("an empty desk", || {
            files_in(&fixture.root.join("state/media")).iter().all(|name| name == "cache")
        })
        .await;
    });
}

#[test]
fn a_page_without_an_end() {
    run(async {
        let fixture = Fixture::with(|options| options.patience.inspecting = Duration::from_secs(5)).await;
        let start = Instant::now();
        let error = fixture.engine.inspect_media(&video(&[("noise", "60")]), Vec::new()).await;
        assert!(
            matches!(&error, Err(Error::Rejected(message)) if message == "this page holds too much"),
            "{error:?}"
        );
        let error = fixture.engine.inspect_media(&video(&[("hang", "page")]), Vec::new()).await;
        assert!(matches!(error, Err(Error::Rejected(_))), "{error:?}");
        assert!(start.elapsed() < Duration::from_secs(20));
    });
}

#[test]
fn a_channel_with_lists_in_it() {
    run(async {
        let fixture = Fixture::new().await;
        let list = |name: &str| {
            let entry =
                json!({ "_type": "url", "url": format!("https://fake.example/{name}"), "title": name });
            video(&[("json", &json!({ "_type": "playlist", "title": name, "entries": [entry] }).to_string())])
        };
        let tab = |url: String| json!({ "_type": "url", "ie_key": "YoutubeTab", "url": url });
        let missing = video(&[("error", "[x] 1: This channel does not have a streams tab")]);
        let channel = json!({
            "_type": "playlist", "title": "A channel", "channel": "Someone",
            "entries": [tab(list("one")), tab(missing), tab(list("two"))],
        });
        let preview = fixture
            .engine
            .inspect_media(&video(&[("json", &channel.to_string())]), Vec::new())
            .await
            .unwrap();
        assert_eq!((preview.title.as_str(), preview.author.as_str()), ("A channel", "Someone"));
        assert_eq!(
            preview.entries.iter().map(|entry| entry.title.as_str()).collect::<Vec<_>>(),
            ["one", "two"]
        );
    });
}
