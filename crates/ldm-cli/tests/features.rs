//! Links, plans, folders and logins with the real engine, and videos with one that pretends.
#![cfg(unix)]

mod support;

use std::fs;
use std::io::Write;
use std::process::Stdio;

use ldm_ipc::protocol::{Empty, Get, GetSettings, Id, List, error_code};
use ldm_ipc::types::{DownloadInfo, DownloadState, ProxyMode};
use ldm_testserver::{Body, Resource, Scheme, ServerLogin, TestServer, content_for};
use serde_json::{Value, json};
use support::*;

const MB: u64 = 1_000_000;

#[track_caller]
fn fail(home: &Home, arguments: &[&str]) -> String {
    let (code, _, error) = outcome(&home.ldm(arguments).output().unwrap());
    assert_ne!(code, Some(0), "{arguments:?} should have failed");
    error
}

fn get(home: &Home, id: u64) -> DownloadInfo {
    home.client().call::<Get>(Id { id }).unwrap()
}

#[track_caller]
fn completed(home: &Home, id: u64) -> DownloadInfo {
    eventually("the download to end", || get(home, id).state == DownloadState::Completed);
    get(home, id)
}

fn endless(server: &TestServer, path: &str) -> String {
    server.mount(path, Resource::new(content_for(path, 500 * MB)).throttle(200_000)).url()
}

#[test]
fn a_pattern_becomes_many_downloads_in_a_folder() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    for name in ["/a1.jpg", "/a2.jpg", "/a[1-2].jpg"] {
        server.file(name, 1000);
    }
    let pattern = server.url("/a[1-2].jpg");
    let added = home.run(&["add", &pattern, "--folder", "Pictures: one", "--follow"]);
    assert_eq!(added.matches("Added").count(), 2, "{added}");
    let folder = home.path().join("Downloads/Pictures_ one");
    assert!(folder.join("a1.jpg").is_file() && folder.join("a2.jpg").is_file(), "{added}");

    let error = fail(&home, &["add", &pattern, "-o", "x.jpg"]);
    assert!(error.contains("--output works with a single link"), "{error}");
    let error = fail(&home, &["add", &server.url("/[1-99999].jpg")]);
    assert!(error.contains("10000 links or more"), "{error}");
    assert_eq!(home.client().call::<List>(Empty {}).unwrap().len(), 2);

    // Brackets that belong to the name.
    let added = home.run(&["add", &pattern, "--literal", "--json"]);
    let added: Value = serde_json::from_str(&added).unwrap();
    assert_eq!(added.as_array().unwrap().len(), 1);
}

#[test]
fn a_known_link_is_loaded_once_more_unless_it_is_on_its_way() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let add = |arguments: &[&str]| {
        let (code, added, hint) = outcome(&home.ldm(&[&["add"], arguments].concat()).output().unwrap());
        assert_eq!(code, Some(0), "{hint}");
        (added, hint)
    };
    let file = server.file("/a.bin", 1000).url();
    assert_eq!(add(&[&file, "-f"]).1, "");
    let (added, hint) = add(&[&file, "-f"]);
    assert!(
        added.starts_with("Added 2: ") && hint.contains("loaded before, as 1, and now once more"),
        "{hint}"
    );

    let slow = endless(&server, "/slow.bin");
    let (first, _) = add(&[&slow]);
    let (second, hint) = add(&[&slow]);
    assert!(first.starts_with("Added 3: ") && first == second, "{second}");
    assert!(hint.contains("in the list already, as 3. '--again'"), "{hint}");
    let json: Value = serde_json::from_str(&add(&[&slow, "--json"]).0).unwrap();
    assert_eq!((json.as_array().unwrap().len(), &json[0]["id"]), (1, &json!(3)));
    assert_eq!(home.client().call::<List>(Empty {}).unwrap().len(), 3);
    home.run(&["pause", "3"]);
    let (_, hint) = add(&[&slow]);
    assert!(hint.contains("as 3, and paused. 'ldm resume 3'"), "{hint}");
    assert!(add(&[&slow, "--again"]).0.starts_with("Added 4: "));

    // One that has failed gets another chance.
    let late = server.url("/late.bin");
    home.run(&["settings", "max-retries", "0"]);
    add(&[&late]);
    eventually("the failure", || get(&home, 5).state == DownloadState::Failed);
    server.file("/late.bin", 1000);
    let (added, hint) = add(&[&late, "-f"]);
    assert!(added.starts_with("Added 5: ") && hint.contains("as 5, and tried again"), "{hint}");
    assert_eq!(get(&home, 5).state, DownloadState::Completed);
}

#[test]
fn a_link_is_taken_whole_or_not_at_all() {
    let home = Home::new();
    let add = |link: &str| -> Vec<String> {
        let added: Value = serde_json::from_str(&home.run(&[
            "add",
            &format!("http://127.0.0.1:1/{link}"),
            "--paused",
            "--json",
        ]))
        .unwrap();
        let path = |info: &Value| info["url"].as_str().unwrap().split_once(":1/").unwrap().1.to_owned();
        added.as_array().unwrap().iter().map(path).collect()
    };
    assert_eq!(add("q.zip?filter={\"x\":1}&sig=abc"), ["q.zip?filter={%22x%22:1}&sig=abc"]);
    assert_eq!(add("q.zip?filter={\"x\":1,\"y\":2}"), ["q.zip?filter={%22x%22:1,%22y%22:2}"]);
    assert_eq!(add("a[1].zip?ids[]=1."), ["a[1].zip?ids[]=1."]);
    assert_eq!(
        add("a[1-2].zip?name=%22b%22&key=2."),
        ["a1.zip?name=%22b%22&key=2.", "a2.zip?name=%22b%22&key=2."]
    );
    let error = fail(&home, &["add", "http://ada:s3cret@127.0.0.1:1/a[1-2].zip?name=\"b\"&key=2"]);
    assert!(error.contains("%22") && error.contains("--literal") && !error.contains("s3cret"), "{error}");
    let hosts =
        home.run(&["add", "http://mirror[1-2].example", "http://[::1]:1/a.bin", "--paused", "--json"]);
    for url in ["\"http://mirror1.example/\"", "\"http://mirror2.example/\"", "\"http://[::1]:1/a.bin\""] {
        assert!(hosts.contains(url), "{hosts}");
    }
}

#[test]
fn a_page_with_a_video_is_pointed_out() {
    let home = Home::new();
    let engine = FakeEngine::start(&home, |method, params| {
        Some(match method {
            "links.read" => Ok(json!([{ "url": params["text"], "kind": "media" }])),
            "download.add" => Ok(download(1, "watch")),
            _ => return None,
        })
    });
    let output = home.ldm(&["add", "https://v.example/1"]).output().unwrap();
    let (code, added, hint) = outcome(&output);
    assert_eq!((code, added.as_str()), (Some(0), "Added 1: /tmp/watch\n"));
    assert!(
        hint.contains("https://v.example/1 looks like a page with a video. 'ldm video <link>'"),
        "{hint}"
    );
    assert_eq!(engine.last("download.add").unwrap()["media"], Value::Null);
}

#[test]
fn downloads_wait_for_their_time() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let files: Vec<String> = (1..=3).map(|n| endless(&server, &format!("/{n}.bin"))).collect();
    let added = home.run(&["add", &files[0], "--at", "+3h"]);
    assert!(added.contains("(Starts at "), "{added}");
    assert!(home.run(&["info", "1"]).contains("'ldm start 1 --now' does not wait"));
    assert_eq!(home.run(&["start", "1", "--now"]), "Started 1: 1.bin\n");
    assert!(get(&home, 1).start_at.is_none());
    let clock = |distance: &str| {
        let text = home.run(&["start", "1", "--at", distance]);
        text.trim().strip_prefix("1: 1.bin · Starts at ").expect("a time").to_owned()
    };
    // Closed now, whatever the time is.
    let window = format!("{}-{}", clock("+2h"), clock("+3h"));
    assert_eq!(get(&home, 1).state, DownloadState::Queued);
    home.run(&["start", "1"]);
    eventually("it to go on", || get(&home, 1).state.is_active());
    assert_eq!(home.run(&["settings", "download-hours", &window]), format!("download-hours  {window}\n"));
    let added = home.run(&["add", &files[1]]);
    assert!(added.contains("(Waits until "), "{added}");
    let list = home.run(&["list"]);
    assert!(list.contains("\nDownloads wait until ") && list.contains("--now"), "{list}");
    home.run(&["add", &files[2], "--now"]);
    assert!(get(&home, 3).state.is_active());

    assert!(home.run(&["queue", "2", "first"]).starts_with("Moved 2 to the top of the queue"));
    let error = fail(&home, &["queue", "3", "up"]);
    assert!(error.contains("only queued downloads"), "{error}");
}

#[test]
fn slow_mode_and_the_end_of_everything() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    home.run(&["add", &endless(&server, "/a.bin")]);
    assert_eq!(home.run(&["slow"]), "Slow mode is off.\n");
    assert_eq!(home.run(&["slow", "on"]), "Slow mode is on: 1.0 MB/s at most.\n");
    let state: Value = serde_json::from_str(&home.run(&["slow", "--json"])).unwrap();
    assert_eq!((&state["is_slow"], &state["slow_limit"]), (&json!(true), &json!(1_000_000)));
    let set = home.run(&["when-done", "shut-down"]);
    assert!(set.starts_with("When everything is done, the computer shuts down."), "{set}");
    let list = home.run(&["list"]);
    assert!(list.contains("Slow mode is on") && list.contains("the computer shuts down"), "{list}");
    assert_eq!(home.run(&["when-done", "nothing"]), "When everything is done, nothing happens.\n");
    assert_eq!(home.run(&["slow", "off"]), "Slow mode is off.\n");
}

#[test]
fn files_are_renamed_moved_and_unpacked() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let source = home.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("read me.txt"), "hello").unwrap();
    let archive = home.path().join("notes.tar.gz");
    let mut tar = std::process::Command::new("tar");
    assert!(tar.arg("czf").arg(&archive).arg("-C").arg(&source).arg(".").status().unwrap().success());
    let mut resource = Resource::html("").content_type("application/gzip");
    resource.body = Body::Bytes(fs::read(&archive).unwrap().into());
    server.mount("/notes.tar.gz", resource);

    home.run(&["add", &server.url("/notes.tar.gz"), "--follow"]);
    assert_eq!(home.run(&["rename", "1", "better"]), "Renamed 1: better.tar.gz\n");
    let moved = home.run(&["move", "1", "elsewhere"]);
    // On a Mac, the way to the temporary folder leads through a link.
    let folder = home.path().join("elsewhere").canonicalize().unwrap();
    assert_eq!(moved, format!("Moved 1: {}\n", folder.join("better.tar.gz").display()));
    assert!(home.run(&["info", "1"]).contains("'ldm unpack 1' unpacks it"));
    assert!(home.run(&["unpack", "1"]).starts_with("Unpacking 1: better.tar.gz"));
    let followed = home.run(&["follow", "1"]);
    assert!(followed.contains("Completed"), "{followed}");
    assert_eq!(fs::read_to_string(folder.join("better/read me.txt")).unwrap(), "hello");
    assert!(home.run(&["info", "1"]).contains("Unpacked"));

    let error = fail(&home, &["unpack", "7"]);
    assert_eq!(error, "ldm: no download 7; 'ldm list' shows them\n");
}

#[test]
fn an_expired_link_is_renewed() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let content = content_for("/file.bin", 3 * MB);
    let old = server.mount("/old/file.bin", Resource::new(content).throttle(MB));
    home.run(&["add", &old.url(), "--referer", "https://page.example/list"]);
    eventually("a part", || get(&home, 1).downloaded > 200_000);
    home.run(&["pause", "1"]);
    old.update(|resource| resource.failure = Resource::new(content).fail(403, u32::MAX).failure);
    home.run(&["resume", "1"]);
    eventually("the failure", || get(&home, 1).state == DownloadState::Failed);
    let info = home.run(&["info", "1"]);
    assert!(info.contains("link has expired") && info.contains("https://page.example/list"), "{info}");

    let waits = home.run(&["renew", "1", "--from-browser"]);
    assert!(waits.contains("in the browser") && waits.contains("https://page.example/list"), "{waits}");
    assert!(get(&home, 1).awaits_link);
    let new = server.mount("/new/file.bin", Resource::new(content));
    home.run(&["renew", "1", &new.url()]);
    content.assert_file(&completed(&home, 1).path());
}

#[test]
fn links_of_a_page_are_listed_and_added() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    for name in ["/one.pdf", "/two.pdf", "/film.mp4"] {
        server.file(name, 500);
    }
    let html = "<title>Course: \x1b[31m1</title><a href='one.pdf'>First</a><a href='two.pdf'>Second</a>\
                <a href='film.mp4'>Film</a><a href='about.html'>About</a>";
    server.mount("/", Resource::html(html));
    let page = server.url("/");
    let list = home.run(&["links", &page]);
    assert!(list.contains(" 2  Documents  two.pdf   Second\n"), "{list}");
    assert!(!list.contains("about.html") && list.contains("1 link to other pages left out"), "{list}");
    assert!(!list.contains('\x1b'));
    assert!(home.run(&["links", &page, "--type", "all"]).contains("Page       "));
    let found: Value =
        serde_json::from_str(&home.run(&["links", &page, "--type", "document", "--json"])).unwrap();
    assert_eq!(found["links"].as_array().unwrap().len(), 2);

    let added = home.run(&["links", &page, "--match", "SECOND", "--add", "--follow"]);
    assert_eq!(added.matches("Added").count(), 1, "{added}");
    let info = completed(&home, 1);
    assert_eq!(info.filename, "two.pdf");
    assert_eq!(info.directory.parent().unwrap(), home.path().join("Downloads"));
    assert_eq!(info.page.as_deref(), Some(page.as_str()));
    home.run(&["links", &page, "--items", "3", "--add", "--folder", "Films"]);
    assert!(completed(&home, 2).path().ends_with("Films/film.mp4"));
    let error = fail(&home, &["links", &page, "--match", "nothing like this", "--add"]);
    assert!(error.contains("no link on this page fits"), "{error}");
    let error = fail(&home, &["links", &page, "--type", "films"]);
    assert!(error.contains("Categories: video, music"), "{error}");
}

#[test]
fn categories_sort_files_into_folders() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let list = home.run(&["category"]);
    assert!(list.contains("video     Videos") && list.contains("not in use"), "{list}");
    let changed = home.run(&["category", "Books", "--types", "epub,.MOBI"]);
    assert!(
        changed.contains("books     Books") && changed.contains("Taken from Documents: epub, mobi"),
        "{changed}"
    );
    home.run(&["settings", "sort-into-folders", "on"]);
    home.run(&["add", &server.file("/novel.epub", 100).url(), "-f"]);
    assert!(completed(&home, 1).path().ends_with("Downloads/Books/novel.epub"));
    home.run(&["add", &server.file("/data.bin", 100).url(), "--category", "music", "-f"]);
    assert!(completed(&home, 2).path().ends_with("Downloads/Music/data.bin"));
    assert!(home.run(&["info", "2"]).contains("Category     Music"));
    let error = fail(&home, &["add", &server.url("/x"), "--category", "films"]);
    assert!(error.contains("there is no category 'films'"), "{error}");
    assert!(home.run(&["category", "books", "--remove"]).contains("The files stay"));
    let categories: Value = serde_json::from_str(&home.run(&["category", "--json"])).unwrap();
    assert_eq!(categories.as_array().unwrap().len(), 6);
}

/// Everything that this program has printed or handed to others.
#[track_caller]
fn assert_secret(home: &Home, texts: &[String]) {
    assert!(texts.iter().all(|text| !text.contains("s3cret")), "{texts:?}");
    let log = fs::read_to_string(home.paths().state_dir.join("engine.log")).unwrap_or_default();
    assert!(!log.contains("s3cret"));
}

#[test]
fn passwords_are_asked_for_and_never_shown() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let login = ServerLogin::new("ada", "s3cret!", Scheme::Basic);
    let file = server.mount("/a.bin", Resource::new(content_for("/a.bin", 1000)).login(login));
    home.run(&["add", &file.url()]);
    eventually("the refusal", || get(&home, 1).state == DownloadState::Failed);
    let host = format!("127.0.0.1:{}", server.port());
    let info = home.run(&["info", "1"]);
    assert!(info.contains(&format!("'ldm login {host}'")), "{info}");

    let mut screen = home.screen(&["login", &host]);
    screen.wait_for("Name for");
    screen.send("ada\r");
    screen.wait_for("Password:");
    screen.send("wrong\x15s3cretx\x7f!\r");
    screen.wait_for("Saved the login");
    assert!(screen.wait_for_exit().success());
    let shown = screen.sent();
    assert_eq!(home.run(&["login"]), format!("{:<15}  NAME\n{host}  ada\n", "SERVER"));
    home.run(&["resume", "1"]);
    completed(&home, 1);

    let mut screen = home.screen(&["login", "other.example"]);
    screen.wait_for("Name for");
    screen.send("bob\r");
    screen.wait_for("Password:");
    screen.send("s3cret\x03");
    screen.wait_for("nothing was changed");
    assert_eq!(screen.wait_for_exit().code(), Some(1));
    screen.assert_modes();

    let mut add = home.ldm(&["login", "ftp.example", "-u", "eve", "--password-file", "-"]);
    let mut child = add.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"s3cret\n").unwrap();
    assert!(child.wait_with_output().unwrap().status.success());
    let logins = home.run(&["login", "--json"]);
    assert!(logins.contains("ftp.example") && !logins.contains("other.example"), "{logins}");
    home.run(&["login", "ftp.example", "--remove"]);
    let with_login = file.url().replacen("://", "://ada:s3cret@", 1);
    let added = home.run(&["add", &with_login, "--again", "--paused", "--json"]);
    assert!(added.contains("ada:***@"), "{added}");
    let (_, known, hint) = outcome(&home.ldm(&["add", &with_login]).output().unwrap());
    fs::write(home.path().join("password.txt"), "s3cret\n").unwrap();
    for _ in 0..2 {
        let login =
            ["login", "ftp://eve:s3cret@ftp.example/", "-u", "eve", "--password-file", "password.txt"];
        assert_eq!(home.run(&login), "Saved the login for ftp.example.\n");
    }
    home.run(&["login", "ftp.example", "--remove"]);
    fs::remove_file(home.path().join("password.txt")).unwrap();
    let error = fail(&home, &["login", "ftp.example", "--remove"]);
    let texts = [
        &["login"][..],
        &["list", "--json"],
        &["list"],
        &["info", "2"],
        &["info", "2", "--json"],
        &["info", "1", "--json"],
    ];
    let texts = texts.map(|arguments| home.run(arguments)).into_iter();
    assert_secret(&home, &texts.chain([shown, logins, error, added, known, hint]).collect::<Vec<_>>());
}

#[test]
fn a_proxy_keeps_its_password_to_itself() {
    let home = Home::new();
    fs::write(home.path().join("proxy.txt"), "socks5h://ada:s3cret@127.0.0.1:1080\n").unwrap();
    let set = home.run(&["proxy", "@proxy.txt", "--except", "local,example.org"]);
    assert_eq!(set, "socks5h://ada:***@127.0.0.1:1080\nReached without it: local,example.org\n");
    let shown = [
        set,
        home.run(&["proxy"]),
        home.run(&["proxy", "--json"]),
        home.run(&["settings"]),
        home.run(&["settings", "--json"]),
        home.run(&["settings", "no-proxy", "local"]),
    ];
    assert_secret(&home, &shown);
    let proxy = home.client().call::<GetSettings>(Empty {}).unwrap().proxy;
    assert_eq!(proxy.url, "socks5h://ada:s3cret@127.0.0.1:1080", "it is still there");
    assert_eq!((proxy.mode, proxy.bypass), (ProxyMode::Manual, vec!["<local>".to_owned()]));

    let mut screen = home.screen(&["proxy", "http://bob@proxy.example:8080"]);
    screen.wait_for("Password for the proxy:");
    screen.send("p@ss\r");
    screen.wait_for("http://bob:***@proxy.example:8080");
    assert!(screen.wait_for_exit().success());
    let proxy = home.client().call::<GetSettings>(Empty {}).unwrap().proxy;
    assert_eq!(proxy.url, "http://bob:p%40ss@proxy.example:8080");
    let error = fail(&home, &["proxy", "nonsense://x"]);
    assert!(error.contains("not the address of a proxy"), "{error}");
    assert!(home.run(&["proxy", "none"]).contains("Without a proxy"));
}

// Videos, without asking any site.

fn download(id: u64, name: &str) -> Value {
    json!({
        "id": id, "url": "", "filename": name, "directory": "/tmp", "state": "queued", "total": null,
        "downloaded": 0, "speed": 0, "eta_seconds": null, "connections": 0, "resumable": null, "speed_limit": 0,
        "error": null, "created_at": 1, "finished_at": null, "kind": "media",
        "text": { "status": "Queued", "size": "", "speed": "", "eta": "", "summary": "Queued" },
    })
}

fn tools(is_ready: bool, progress: Option<f64>) -> Value {
    let tool = |name: &str| json!({ "name": name, "purpose": "x", "is_required": true, "origin": if is_ready { "own" } else { "missing" } });
    json!({
        "is_supported": true, "is_ready": is_ready, "tools": [tool("yt-dlp"), tool("FFmpeg")],
        "download_size": if is_ready { 0 } else { 72_000_000 }, "progress": progress,
    })
}

fn with_videos(home: &Home, has_tools: bool) -> FakeEngine {
    use std::sync::atomic::{AtomicU32, Ordering};
    let steps = AtomicU32::new(if has_tools { 9 } else { 0 });
    FakeEngine::start(home, move |method, params| {
        let is_ready = steps.load(Ordering::SeqCst) >= 3;
        let url = params["url"].as_str().unwrap_or_default();
        Some(match method {
            "settings.get" => {
                Ok(json!({ "media": { "format": "best", "max_height": 720, "subtitles": ["en"] } }))
            }
            "media.inspect" if !is_ready => Err((error_code::NEEDS_TOOLS, "programs are missing".into())),
            "media.inspect" if url.ends_with("list") => {
                let entry = |n: u32| json!({ "url": format!("https://v.example/{n}"), "title": format!("Part {n}/3"), "duration": 60 * n });
                Ok(
                    json!({ "url": url, "title": "All\u{1b}[2J/of it", "entries": [entry(1), entry(2), entry(3)] }),
                )
            }
            "media.inspect" if url.ends_with("login") => {
                Err((error_code::NEEDS_LOGIN, "the site wants you to log in for this video".into()))
            }
            "media.inspect" => Ok(json!({
                "url": "https://v.example/watch", "title": "A film", "author": "Ada", "site": "Example",
                "duration": 75, "thumbnail": "AAAA", "audio_size": 1_000_000,
                "qualities": [{ "height": 1080, "fps": 60, "is_hdr": true, "size": 90_000_000 }],
                "subtitles": [{ "language": "en", "name": "English" }],
            })),
            "media.tools" | "media.install_tools" if is_ready => Ok(tools(true, None)),
            "media.install_tools" => {
                steps.store(1, Ordering::SeqCst);
                Ok(tools(false, Some(0.1)))
            }
            "media.tools" if steps.load(Ordering::SeqCst) == 0 => Ok(tools(false, None)),
            "media.tools" => {
                steps.fetch_add(1, Ordering::SeqCst);
                Ok(if steps.load(Ordering::SeqCst) >= 3 {
                    tools(true, None)
                } else {
                    tools(false, Some(0.6))
                })
            }
            "download.add" => Ok(download(1, params["filename"].as_str().unwrap_or("video"))),
            _ => return None,
        })
    })
}

#[test]
fn videos_with_a_choice_of_quality() {
    let home = Home::new();
    let engine = with_videos(&home, true);
    let list = home.run(&["video", "https://v.example/1", "--list"]);
    assert!(list.starts_with("A film\nAda · Example · 1 min 15 s\n"), "{list}");
    assert!(list.contains("1080p60 HDR   90.0 MB") && list.contains("Sound only"), "{list}");
    let list = home.run(&["video", "https://v.example/1", "--list", "--json"]);
    assert!(!list.contains("AAAA"));
    assert!(engine.last("download.add").is_none());

    assert_eq!(home.run(&["video", "https://v.example/1"]), "Added 1: /tmp/A film\n");
    let request = engine.last("download.add").unwrap();
    assert_eq!(request["url"], "https://v.example/watch");
    assert_eq!(request["if_known"], "refuse");
    assert_eq!(
        request["media"],
        json!({ "format": "best", "max_height": 720, "subtitles": ["en"], "cookies": [] })
    );
    home.run(&["video", "https://v.example/1", "--mp3", "--subs", "none", "--again", "-o", "song"]);
    let request = engine.last("download.add").unwrap();
    assert_eq!((&request["media"]["format"], &request["filename"]), (&json!("mp3"), &json!("song")));
    assert_eq!(request["media"]["subtitles"], json!([]));
}

#[test]
fn playlists_become_folders() {
    let home = Home::new();
    let engine = with_videos(&home, true);
    let list = home.run(&["video", "https://v.example/list", "--list"]);
    assert!(list.contains(" 2         2 min  Part 2/3") && !list.contains('\x1b'), "{list}");
    let added = home.run(&["video", "https://v.example/list", "--items", "2-3", "--quality", "best"]);
    assert_eq!(added.matches("Added").count(), 2);
    let request = engine.last("download.add").unwrap();
    assert_eq!(request["url"], "https://v.example/3");
    assert_eq!((&request["filename"], &request["media"]["max_height"]), (&json!("Part 3_3"), &Value::Null));
    assert_eq!(request["folder"], "All\u{1b}[2J_of it", "the engine makes a harmless name of it");
    let error = fail(&home, &["video", "https://v.example/list", "--items", "4"]);
    assert!(error.contains("there is no video 4, only 3"), "{error}");
}

#[test]
fn a_login_of_the_browser_comes_from_a_file() {
    let home = Home::new();
    let engine = with_videos(&home, true);
    let error = fail(&home, &["video", "https://v.example/login"]);
    assert!(error.contains("--cookies FILE"), "{error}");
    fs::write(home.path().join("cookies.txt"), ".v.example\tTRUE\t/\tTRUE\t0\tid\ts3cret\n").unwrap();
    let error = fail(&home, &["video", "https://v.example/login", "--cookies", "cookies.txt"]);
    assert!(!error.contains("--cookies") && !error.contains("s3cret"), "{error}");
    assert_eq!(engine.last("media.inspect").unwrap()["cookies"][0]["value"], "s3cret");
}

#[test]
fn programs_for_videos_are_never_fetched_unasked() {
    let home = Home::new();
    let engine = with_videos(&home, false);
    let error = fail(&home, &["video", "https://v.example/1"]);
    assert!(error.contains("Videos need yt-dlp and FFmpeg") && error.contains("(72.0 MB)"), "{error}");
    assert!(error.contains("'ldm video-tools install' gets them"), "{error}");
    let mut screen = home.screen(&["video", "https://v.example/1"]);
    screen.wait_for("Get them? [y/N]");
    screen.send("\r");
    assert_eq!(screen.wait_for_exit().code(), Some(1));
    assert!(engine.last("media.install_tools").is_none());

    let mut screen = home.screen(&["video", "https://v.example/1"]);
    screen.wait_for("Get them? [y/N]");
    screen.send("y\r");
    screen.wait_for("Getting the programs");
    screen.wait_for("Added 1: /tmp/A film");
    assert!(screen.wait_for_exit().success());
    let shown = home.run(&["video-tools"]);
    assert!(shown.contains("yt-dlp  fetched by this program"), "{shown}");
}
