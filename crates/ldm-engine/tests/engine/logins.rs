use std::fs;

use ldm_engine::Error;
use ldm_testserver::{Resource, Scheme, ServerLogin, TestServer, content_for};

use crate::support::*;

fn protected(path: &str, scheme: Scheme) -> (Resource, ServerLogin) {
    let login = ServerLogin::new("me", "top secret", scheme);
    (Resource::new(content_for(path, 6 * MB)).throttle(6 * MB).login(login.clone()), login)
}

fn host(server: &TestServer) -> String {
    format!("127.0.0.1:{}", server.port())
}

#[test]
fn saved_logins_are_used_when_a_server_asks() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        t.engine.set_login(&host(&t.server), "me".into(), "top secret".into()).await.unwrap();
        let schemes = [Scheme::Basic, Scheme::DigestMd5, Scheme::DigestSha256];
        for (scheme, path) in schemes.into_iter().zip(["/basic", "/md5", "/sha256"]) {
            let (resource, login) = protected(path, scheme);
            let file = t.server.mount(path, resource);
            let id = t.add(file.url()).await;
            t.delivers(id, file.content()).await;
            // Asked once, and told the others at once.
            let refusals = file.hits().iter().filter(|hit| hit.status == 401).count();
            assert!(refusals <= 2, "{scheme:?}: {refusals} refusals, {} questions", login.asked());
            assert!(file.hits()[0].header("authorization").is_none() || scheme != Scheme::Basic);
        }
        // Nobody hears a password without asking.
        let open = t.server.file("/open.bin", KB);
        let id = t.add(open.url()).await;
        t.completed(id).await;
        assert!(
            t.server
                .hits()
                .iter()
                .all(|hit| hit.header("authorization").is_none_or(|a| !a.contains("top secret")))
        );
    });
}

#[test]
fn questions_that_get_old() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let (_, mut login) = protected("/a.bin", Scheme::DigestSha256);
        login.uses = 1;
        let content = content_for("/a.bin", 6 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(6 * MB).login(login));
        let id = t.add(file.url().replace("://", "://me:top%20secret@")).await;
        t.delivers(id, content).await;
    });
}

#[test]
fn a_login_in_the_address_wins() {
    run(async {
        let t = Fixture::new().await;
        t.engine.set_login(&host(&t.server), "me".into(), "wrong".into()).await.unwrap();
        let (resource, _) = protected("/a.bin", Scheme::DigestMd5);
        let file = t.server.mount("/a.bin", resource);
        let id = t.add(file.url()).await;
        let error = t.failed(id).await.error.unwrap();
        assert!(error.contains("refuses the name or password") && error.contains("401"), "{error}");
        let id = t.add(file.url().replace("://", "://me:top%20secret@")).await;
        t.delivers(id, file.content()).await;
    });
}

#[test]
fn logins_stay_with_their_server() {
    run(async {
        let t = Fixture::new().await;
        let elsewhere = TestServer::start().await;
        for server in [&t.server, &elsewhere] {
            t.engine.set_login(&host(server), "me".into(), "top secret".into()).await.unwrap();
        }
        let (resource, _) = protected("/a.bin", Scheme::Basic);
        let foreign = elsewhere.mount("/a.bin", resource);
        t.server.mount("/to", Resource::redirect(302, foreign.url()));
        // Not even that of the other server, or anybody could send the user's name around.
        let id = t.add(t.server.url("/to")).await;
        let error = t.failed(id).await.error.unwrap();
        assert_eq!(error, "the server answered 401 Unauthorized");
        assert!(foreign.hits().iter().all(|hit| hit.header("authorization").is_none()));
        // A mirror gets none either.
        let origin = t.server.mount("/a.bin", Resource::new(foreign.content()).throttle(2 * MB));
        let id = t.add_request(request(origin.url(), |r| r.mirrors = vec![foreign.url()])).await;
        t.delivers(id, foreign.content()).await;
        assert!(foreign.hits().iter().all(|hit| hit.header("authorization").is_none()));
    });
}

#[test]
fn the_list_of_logins() {
    run(async {
        let mut t = Fixture::new().await;
        let set = async |t: &Fixture, host: &str, name: &str, password: &str| {
            t.engine.set_login(host, name.into(), password.into()).await
        };
        set(&t, "https://Files.example.org/some/file", "me", "topsecret").await.unwrap();
        set(&t, "a.example:8080", "you", "").await.unwrap();
        let logins = set(&t, "files.example.org", "me too", "topsecret").await.unwrap();
        let shown: Vec<_> =
            logins.iter().map(|login| (login.host.as_str(), login.username.as_str())).collect();
        assert_eq!(shown, [("a.example:8080", "you"), ("files.example.org", "me too")]);
        for (host, name) in [("", "me"), ("a b", "me"), ("a.example", ""), ("a.example", "a\r\nb")] {
            assert!(matches!(set(&t, host, name, "x").await, Err(Error::Invalid(_))), "{host} {name}");
        }

        let file = t.state_dir().join("logins.json");
        assert!(fs::read_to_string(&file).unwrap().contains("topsecret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(!fs::read_to_string(t.state_dir().join("settings.json")).unwrap().contains("topsecret"));
        t.restart().await;
        assert_eq!(t.engine.logins(), logins);
        assert!(!format!("{:?}", t.engine.logins()).contains("topsecret"));
        t.engine.remove_login("a.example:8080").await.unwrap();
        assert_eq!(t.engine.remove_login("FILES.example.org").await.unwrap(), []);
        assert!(!fs::read_to_string(&file).unwrap().contains("topsecret"));
    });
}

/// Its password would stay in the list for good. The saved one takes its place.
#[test]
fn a_finished_download_keeps_only_the_name() {
    run(async {
        let t = Fixture::new().await;
        for (scheme, path) in [(Scheme::Basic, "/basic"), (Scheme::DigestSha256, "/digest")] {
            let (resource, _) = protected(path, scheme);
            let file = t.server.mount(path, resource);
            let id = t.add(file.url().replace("://", "://me:top%20secret@")).await;
            t.delivers(id, file.content()).await;
            let url = t.get(id).url;
            assert_eq!(url, file.url().replace("://", "://me@"));
            let state = t.state_dir().join(format!("downloads/{id}.json"));
            eventually("its end", || !fs::read_to_string(&state).unwrap_or_default().contains("secret"))
                .await;

            t.engine.set_login(&host(&t.server), "somebody else".into(), "top secret".into()).await.unwrap();
            let again = t.add(&url).await;
            let error = t.failed(again).await.error.unwrap();
            assert!(error.contains("refuses the name or password"), "{error}");
            t.engine.set_login(&host(&t.server), "me".into(), "top secret".into()).await.unwrap();
            t.engine.resume(again).await.unwrap();
            t.delivers(again, file.content()).await;
        }
    });
}
