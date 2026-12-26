use std::path::PathBuf;

use ldm_engine::types::{Category, DownloadState, Settings};
use ldm_testserver::{Resource, content_for};

use crate::support::*;

fn sorted() -> ldm_engine::types::SettingsPatch {
    patch(|s| s.sort_into_folders = Some(true))
}

#[test]
fn by_the_name_of_the_file() {
    run(async {
        let t = Fixture::new().await;
        let video = t.server.file("/Film.MKV", KB);
        let info = t.engine.add(request(video.url(), |_| {})).await.unwrap();
        assert_eq!((info.category.as_deref(), &info.directory), (Some("video"), &t.downloads()));
        t.completed(info.id).await;
        let other = t.add(t.server.file("/unknown.xyz", KB).url()).await;
        assert_eq!(t.get(other).category, None);

        // The user knows better, and changes categories later.
        let chosen = request(video.url(), |r| r.category = Some("document".into()));
        let chosen = t.add_request(chosen).await;
        assert_eq!(t.completed(chosen).await.category.as_deref(), Some("document"));
        let unknown = request(video.url(), |r| r.category = Some("nonsense".into()));
        assert!(t.engine.add(unknown).await.is_err());

        let mine = Category {
            id: "mine".into(),
            name: "Mine".into(),
            folder: String::new(),
            extensions: vec![".XYZ".into()],
        };
        t.engine.update_settings(patch(|s| s.categories = Some(vec![mine]))).await.unwrap();
        assert_eq!(t.get(other).category.as_deref(), Some("mine"));
        assert_eq!((t.get(info.id).category, t.get(chosen).category), (None, None));
    });
}

#[test]
fn files_go_into_the_folder_of_their_category() {
    run(async {
        let t = Fixture::with(sorted()).await;
        let song = t.server.file("/song.mp3", KB);
        let id = t.add(song.url()).await;
        t.delivers(id, song.content()).await;
        assert_eq!(t.get(id).directory, t.downloads().join("Music"));
        let id = t.add(t.server.file("/x.unknown", KB).url()).await;
        assert_eq!(t.completed(id).await.directory, t.downloads());

        // A folder that somebody has chosen counts.
        let own = t.root().join("own");
        let id = t.add_request(request(song.url(), |r| r.directory = Some(own.clone()))).await;
        assert_eq!(t.completed(id).await.directory, own);
        let id = t.add_request(request(song.url(), |r| r.category = Some("video".into()))).await;
        assert_eq!(t.completed(id).await.directory, t.downloads().join("Videos"));
    });
}

#[test]
fn the_name_is_known_after_the_first_answer() {
    run(async {
        let mut t = Fixture::with(sorted()).await;
        let content = content_for("/get", 4 * MB);
        let resource =
            Resource::new(content).disposition("attachment; filename=\"book.pdf\"").throttle(200 * KB);
        let file = t.server.mount("/get", resource);
        let id = t.add(file.url()).await;
        t.progress(id, 200 * KB).await;
        let documents = t.downloads().join("Documents");
        assert_eq!(files_in(&documents), ["book.pdf.part"]);
        assert_eq!(files_in(&t.downloads()), ["Documents"]);
        assert_eq!(t.get(id).directory, documents);

        // Once there is data, it stays, whatever the settings say.
        t.engine.update_settings(patch(|s| s.sort_into_folders = Some(false))).await.unwrap();
        t.restart().await;
        file.update(|resource| resource.throttle = 0);
        t.delivers(id, content).await;
        assert_eq!(files_in(&documents), ["book.pdf"]);

        // The answer to a verified add tells it at once.
        t.engine.update_settings(sorted()).await.unwrap();
        let info = t.engine.add(request(file.url(), |r| r.verify = true)).await.unwrap();
        assert_eq!((info.directory, info.filename.as_str()), (documents, "book (1).pdf"));
        t.completed(info.id).await;
    });
}

#[test]
fn a_folder_for_what_belongs_together() {
    run(async {
        let t = Fixture::new().await;
        let (a, b) = (t.server.file("/a.mp3", KB), t.server.file("/b.mp3", KB));
        for file in [&a, &b] {
            let id = t.add_request(request(file.url(), |r| r.folder = Some("../My: Album.".into()))).await;
            t.completed(id).await;
        }
        assert_eq!(files_in(&t.downloads().join("My_ Album")), ["a.mp3", "b.mp3"]);

        t.engine.update_settings(sorted()).await.unwrap();
        let own = t.root().join("own");
        for (directory, expected) in
            [(None, t.downloads().join("Music/Album")), (Some(own.clone()), own.join("Album"))]
        {
            let request = request(a.url(), |r| (r.directory, r.folder) = (directory, Some("Album".into())));
            assert_eq!(t.engine.add(request).await.unwrap().directory, expected);
        }
        for nothing in ["", "..", "/"] {
            let id = t.add_request(request(a.url(), |r| {
                (r.folder, r.directory) = (Some(nothing.into()), Some(t.downloads()));
            }));
            assert_eq!(t.completed(id.await).await.directory, t.downloads());
        }
    });
}

#[test]
fn a_new_name_can_change_the_category() {
    run(async {
        let t =
            Fixture::with(patch(|s| (s.max_concurrent, s.sort_into_folders) = (Some(1), Some(true)))).await;
        let slow = Resource::new(content_for("/slow", 4 * MB)).throttle(200 * KB);
        let running = t.add(t.server.mount("/slow", slow).url()).await;
        let named = Resource::new(content_for("/file.zip", KB)).disposition("attachment; filename=film.mp4");
        let id = t.add(t.server.mount("/file.zip", named).url()).await;
        let info = t.get(id);
        assert_eq!((info.state, info.category.as_deref()), (DownloadState::Queued, Some("archive")));
        assert_eq!(info.directory, t.downloads().join("Archives"));
        t.engine.remove(running, true).await.unwrap();
        let info = t.completed(id).await;
        assert_eq!((info.category.as_deref(), info.directory), (Some("video"), t.downloads().join("Videos")));
        assert!(!t.downloads().join("Archives").exists());
    });
}

#[test]
fn absolute_folders() {
    run(async {
        let t = Fixture::with(sorted()).await;
        let elsewhere = t.root().join("elsewhere");
        let mut categories = Category::defaults();
        categories[0].folder = elsewhere.to_str().unwrap().into();
        t.engine.update_settings(patch(|s| s.categories = Some(categories.clone()))).await.unwrap();
        let id = t.add(t.server.file("/a.mp4", KB).url()).await;
        assert_eq!(t.completed(id).await.directory, elsewhere);

        categories[0].folder = "../outside".into();
        assert!(t.engine.update_settings(patch(|s| s.categories = Some(categories))).await.is_err());
    });
}

/// Another version, or somebody with an editor.
#[test]
fn damaged_settings_do_not_keep_the_engine_from_starting() {
    run(async {
        let mut t = Fixture::new().await;
        t.engine.shutdown().await;
        t.drop_engine();
        let path: PathBuf = t.state_dir().join("settings.json");
        let mut settings: Settings = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        settings.categories[0].folder = "../..".into();
        settings.download_hours.from = 5000;
        settings.connections = 3;
        std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
        t.reopen().await;
        let settings = t.engine.settings();
        assert_eq!((settings.categories, settings.connections), (Category::defaults(), 3));
        assert_eq!(settings.download_hours, Settings::default().download_hours);
    });
}
