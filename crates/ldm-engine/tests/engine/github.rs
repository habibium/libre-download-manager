//! Release files of GitHub with the proxies from the settings. All hosts are test servers.

use std::time::{Duration, Instant};

use ldm_engine::types::{AddRequest, SettingsPatch, SourceRole};
use ldm_testserver::{Content, Handle, Resource, content_for};

use crate::network::*;
use crate::support::*;

const FILE: &str = "/o/r/releases/download/v1/tool.zip";
const API: &str = "/repos/o/r/releases/tags/v1";
const SIZE: u64 = 24 * MB;

fn content() -> Content {
    content_for(FILE, SIZE)
}

fn release(files: &[(&str, Content, bool)]) -> Resource {
    let assets = files.iter().map(|(name, content, has_digest)| {
        let digest = if *has_digest { format!("\"sha256:{}\"", content.sha256()) } else { "null".to_owned() };
        format!(r#"{{"name":"{name}","size":{},"digest":{digest},"state":"uploaded"}}"#, content.size)
    });
    let text = format!(r#"{{"tag_name":"v1","assets":[{}]}}"#, assets.collect::<Vec<_>>().join(","));
    Resource::html(text).content_type("application/json; charset=utf-8")
}

struct World {
    t: Fixture,
    hosts: [Host; 5],
    file: Handle,
    api: Handle,
    proxies: [Handle; 2],
}

/// As github.com, which redirects to a signed address elsewhere.
async fn world(change: impl FnOnce(&mut SettingsPatch)) -> World {
    let names = ["github.com", "storage.test", "api.github.com", "proxy-a.test", "proxy-b.test"];
    let settings = patch(|s| {
        s.github_proxies = Some(["https://proxy-a.test/", "https://proxy-b.test"].map(str::to_owned).into());
        change(s);
    });
    let (t, hosts) = network(names, settings).await;
    let [github, storage, api, proxy_a, proxy_b] = &hosts;
    let file = storage.server.mount("/signed", Resource::new(content()).bandwidth(4 * MB));
    github.server.mount(FILE, storage.redirect_to("/signed"));
    let api = api.server.mount(API, release(&[("other", content(), false), ("tool.zip", content(), true)]));
    let proxies = [proxy_a, proxy_b].map(|proxy| {
        let resource = Resource::new(content()).bandwidth(2 * MB);
        proxy.server.mount(&format!("/https://github.com{FILE}"), resource)
    });
    World { t, file, api, proxies, hosts }
}

#[test]
fn proxies_help_with_release_files() {
    run_timed(async || {
        let w = world(|_| {}).await;
        let start = Instant::now();
        let id = w.t.add(w.hosts[0].url(FILE)).await;
        w.t.wait(id, "all sources", |info| info.sources == 3).await;
        assert_eq!(w.t.source(id, "proxy-a.test").role, SourceRole::Proxy);
        assert!(w.t.delivers(id, content()).await.verified);
        assert!(start.elapsed().as_secs_f64() < 5.0, "{:?} instead of 6 s", start.elapsed());
        assert!(shares(&w.t, id, content()).iter().all(|&share| share > 2 * MB));
        w.proxies.iter().chain([&w.api]).for_each(assert_anonymous);

        // GitHub allows few questions, so the same is not asked twice.
        let again = w.t.add(w.hosts[0].url(FILE)).await;
        assert!(w.t.delivers(again, content()).await.verified);
        assert_eq!(w.api.hits().len(), 1);
    });
}

/// The link to the latest release leads to a certain one, which the proxies have to use as well.
#[test]
fn the_latest_release() {
    run(async {
        let w = world(|_| {}).await;
        let latest = "/o/r/releases/latest/download/tool.zip";
        let github = &w.hosts[0];
        github.server.mount(latest, github.redirect_to(FILE));
        let id = w.t.add(github.url(latest)).await;
        w.t.wait(id, "all sources", |info| info.sources == 3).await;
        assert!(w.t.delivers(id, content()).await.verified);
    });
}

#[test]
fn nothing_is_asked_with_mirrors_switched_off() {
    run(async {
        let w = world(|s| s.use_mirrors = Some(false)).await;
        let id = w.t.add(w.hosts[0].url(FILE)).await;
        assert!(!w.t.delivers(id, content()).await.verified);
        assert!(w.api.hits().is_empty() && w.proxies.iter().all(|proxy| proxy.hits().is_empty()));
    });
}

/// Private repositories, old files, and a GitHub that has heard enough questions.
#[test]
fn without_a_checksum_there_are_no_proxies() {
    run(async {
        let reset = (std::time::SystemTime::now() + Duration::from_secs(1800))
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let refused = Resource::html("{}")
            .fail(403, u32::MAX)
            .header("X-RateLimit-Remaining", "0")
            .header("X-RateLimit-Reset", &reset.to_string());
        for (answer, reason) in [
            (Resource::html("{}").fail(404, u32::MAX), "no public checksum"),
            (release(&[("tool.zip", content(), false)]), "no public checksum"),
            (release(&[("tool.zip", Content::new(1, SIZE + 1), true)]), "no public checksum"),
            (release(&[]), "no public checksum"),
            (Resource::html("not json"), "right now"),
            (refused, "right now"),
        ] {
            let w = world(|_| {}).await;
            w.api.update(|resource| *resource = answer);
            w.file.update(|resource| resource.bandwidth = 24 * MB);
            let sources = |id| w.t.engine.details(id).unwrap().sources;
            for _ in 0..2 {
                let id = w.t.add(w.hosts[0].url(FILE)).await;
                assert!(!w.t.delivers(id, content()).await.verified);
                assert_eq!(sources(id).len(), 3);
                for source in &sources(id)[1..] {
                    assert!(source.note.as_ref().is_some_and(|note| note.contains(reason)), "{source:?}");
                }
            }
            assert_eq!(w.api.hits().len(), 1);
            assert!(w.proxies.iter().all(|proxy| proxy.hits().is_empty()));
        }
    });
}

/// As from the browser of somebody who is signed in. GitHub tells everybody about the file.
#[test]
fn cookies_do_not_matter_for_public_files() {
    run(async {
        let w = world(|_| {}).await;
        let signed_in = |r: &mut AddRequest| r.cookies = Some("user_session=secret".into());
        let id = w.t.add_request(request(w.hosts[0].url(FILE), signed_in)).await;
        w.t.wait(id, "all sources", |info| info.sources == 3).await;
        assert!(w.t.delivers(id, content()).await.verified);
        w.proxies.iter().chain([&w.api]).for_each(assert_anonymous);
    });
}

#[test]
fn private_files_stay_away_from_the_proxies() {
    run(async {
        let w = world(|_| {}).await;
        // What GitHub says to somebody who is not signed in.
        w.api.update(|resource| *resource = Resource::html("{}").fail(404, u32::MAX));
        // The server of the files publishes a checksum all the same.
        w.file.update(|resource| *resource = Resource::new(content()).bandwidth(24 * MB).digest());
        let signed_in = |r: &mut AddRequest| r.cookies = Some("user_session=secret".into());
        let id = w.t.add_request(request(w.hosts[0].url(FILE), signed_in)).await;
        assert!(w.t.delivers(id, content()).await.verified);
        assert!(w.proxies.iter().all(|proxy| proxy.hits().is_empty()));
        assert_anonymous(&w.api);
    });
}

/// The answer of the API may take longer than the file.
#[test]
fn small_files_are_verified_too() {
    run_timed(async || {
        let w = world(|_| {}).await;
        let small = content_for("/small", 100 * KB);
        w.file.update(|resource| *resource = Resource::new(small));
        w.api.update(|resource| {
            *resource = release(&[("tool.zip", small, true)]).delay(Duration::from_millis(700));
        });
        let id = w.t.add(w.hosts[0].url(FILE)).await;
        assert!(w.t.delivers(id, small).await.verified);
        // Nobody needs help with these.
        assert!(w.proxies.iter().all(|proxy| proxy.hits().is_empty()));

        w.t.engine.remove(id, true).await.unwrap();
        w.api.update(|resource| resource.delay = Duration::from_secs(20));
        w.hosts[0].server.mount("/o/r/releases/download/v2/tool.zip", w.hosts[1].redirect_to("/signed"));
        w.hosts[2].server.mount("/repos/o/r/releases/tags/v2", w.api.resource());
        let start = Instant::now();
        let id = w.t.add(w.hosts[0].url("/o/r/releases/download/v2/tool.zip")).await;
        assert!(!w.t.delivers(id, small).await.verified);
        assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
    });
}
