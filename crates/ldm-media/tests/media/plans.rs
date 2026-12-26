//! What the engine does with every download, and with videos as well.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ldm_engine::Error;
use ldm_engine::types::{AddRequest, DownloadState, IfKnown, MediaFormat, MediaRequest};

use crate::support::*;

#[test]
fn already_in_the_list() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(video(&[])).await;
        let request = |media| AddRequest { media, if_known: IfKnown::Refuse, ..AddRequest::new(video(&[])) };
        let again = fixture.engine.add(request(Some(MediaRequest::default()))).await;
        assert!(matches!(again, Err(Error::Known(known)) if known == id), "{again:?}");
        assert_eq!(fixture.engine.list().len(), 1);
        // The page itself is something else.
        assert!(fixture.engine.add(AddRequest { start_paused: true, ..request(None) }).await.is_ok());
        fixture.completed(id).await;
    });
}

#[test]
fn only_pages_of_the_web() {
    run(async {
        let fixture = Fixture::new().await;
        for url in
            ["ftp://fake.example/a.mp4", "magnet:?xt=urn:btih:0123456789012345678901234567890123456789"]
        {
            let request = AddRequest { media: Some(MediaRequest::default()), ..AddRequest::new(url) };
            let refused = fixture.engine.add(request).await;
            assert!(matches!(refused, Err(Error::Invalid(_))), "{url}: {refused:?}");
        }
        assert!(matches!(
            fixture.engine.inspect_media("ftp://fake.example/a.mp4", Vec::new()).await,
            Err(Error::Invalid(_))
        ));
    });
}

#[test]
fn in_the_folder_of_its_category() {
    run(async {
        let fixture = Fixture::new().await;
        fixture.settings(|patch| patch.sort_into_folders = Some(true)).await;
        let film = fixture.add(video(&[("n", "1"), ("ext", "webm")])).await;
        assert_eq!(fixture.get(film).category.as_deref(), Some("video"));
        let song = fixture
            .request(video(&[("n", "2")]), |request| {
                request.media = Some(media(MediaFormat::Mp3));
                request.folder = Some("A list".into());
            })
            .await;
        let film = fixture.completed(film).await;
        assert_eq!(film.path(), fixture.downloads().join("Videos").join("A video.webm"));
        let song = fixture.completed(song).await;
        assert_eq!(song.path(), fixture.downloads().join("Music").join("A list").join("A video.mp3"));
        assert_eq!((film.category.as_deref(), song.category.as_deref()), (Some("video"), Some("music")));
        assert_eq!(fixture.files(), ["Music", "Videos"]);
        for folder in [film.directory, song.directory] {
            assert_eq!(files_in(&folder).len(), 1);
        }
    });
}

#[test]
fn at_a_time_of_its_own() {
    run(async {
        let fixture = Fixture::new().await;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let id = fixture.request(video(&[]), |request| request.start_at = Some(now + 3600)).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let info = fixture.get(id);
        assert_eq!((info.state, info.start_at), (DownloadState::Queued, Some(now + 3600)));
        assert!(info.text.status.starts_with("Starts "), "{}", info.text.status);
        assert!(fixture.calls().is_empty());
        fixture.engine.resume(id).await.unwrap();
        fixture.completed(id).await;
    });
}

#[test]
fn moved_and_renamed() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(video(&[("parts", "1:400000"), ("rate", "400000")])).await;
        fixture.progress(id, 50_000).await;
        // Its data is in pieces that belong to yt-dlp.
        let refused = fixture.engine.relocate(id, Some("Film".into()), None).await;
        assert!(matches!(refused, Err(Error::WrongState(_))), "{refused:?}");
        fixture.completed(id).await;
        let folder = fixture.root.join("elsewhere");
        let info = fixture.engine.relocate(id, Some("Film".into()), Some(folder.clone())).await.unwrap();
        assert_eq!(info.path(), folder.join("Film.mp4"));
        assert!(info.path().is_file() && fixture.files().is_empty());
        fixture.engine.remove(id, true).await.unwrap();
        assert!(files_in(&folder).is_empty());
    });
}
