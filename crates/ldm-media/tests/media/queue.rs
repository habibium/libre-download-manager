//! Among other downloads: places, limits, logins and proxies.

use std::fs;
use std::time::{Duration, Instant};

use ldm_engine::types::{DownloadState, MediaRequest, Priority, ProxyMode, ProxySettings};

use crate::support::*;

const LONG: [(&str, &str); 1] = [("parts", "137:3000000,251:50000")];

fn long(more: &[(&str, &str)]) -> String {
    video(&[&LONG, more].concat())
}

#[test]
fn places_and_priorities() {
    run(async {
        let fixture = Fixture::new().await;
        fixture.settings(|patch| patch.max_concurrent = Some(1)).await;
        let first = fixture.add(long(&[("rate", "2000000")])).await;
        fixture.progress(first, 100_000).await;
        let second = fixture.add(video(&[("n", "2")])).await;
        assert_eq!(fixture.get(second).state, DownloadState::Queued);
        let urgent = fixture.request(video(&[("n", "3")]), |request| request.priority = Priority::High).await;
        fixture.completed(urgent).await;
        assert!(fixture.get(first).downloaded >= 100_000 && !fixture.get(first).state.is_finished());
        fixture.completed(first).await;
        fixture.completed(second).await;

        // A live stream does not come back.
        let live = fixture.add(video(&[("live", "1"), ("parts", "95:1")])).await;
        fixture.progress(live, 5000).await;
        let urgent = fixture.request(video(&[("n", "4")]), |request| request.priority = Priority::High).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(fixture.get(live).state, DownloadState::Downloading);
        assert_eq!(fixture.get(urgent).state, DownloadState::Queued);
        fixture.engine.pause(live).await.unwrap();
        fixture.completed(urgent).await;
    });
}

#[test]
fn without_a_network() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.add(long(&[("rate", "2000000")])).await;
        fixture.progress(id, 100_000).await;
        fixture.engine.hold().await;
        let info = fixture.get(id);
        assert_eq!(info.state, DownloadState::Queued);
        assert!(info.downloaded >= 100_000);
        fixture.engine.release();
        let info = fixture.completed(id).await;
        assert!(fs::read(info.path()).unwrap() == joined(&[("137", 3_000_000), ("251", 50_000)]));
    });
}

#[test]
fn a_new_limit_counts_at_once() {
    run(async {
        let fixture = Fixture::new().await;
        let id = fixture.request(long(&[("rate", "400000")]), |request| request.speed_limit = 100_000).await;
        fixture.progress(id, 20_000).await;
        assert_eq!(fixture.calls()[0].option("--limit-rate"), Some("100000"));
        assert_eq!(fixture.calls()[0].option("--concurrent-fragments"), Some("1"));
        let start = Instant::now();
        fixture.engine.set_speed_limit(id, 0).await.unwrap();
        eventually("another call", || fixture.calls().len() == 2).await;
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_eq!(fixture.calls()[1].option("--limit-rate"), None);
        assert_eq!(fixture.calls()[1].option("--concurrent-fragments"), Some("8"));
        assert!(!fixture.starts().iter().all(|start| start.ends_with("-0")), "it began again");
        // Nothing to see of that.
        assert_eq!(fixture.get(id).state, DownloadState::Downloading);

        fixture.settings(|patch| patch.speed_limit = Some(150_000)).await;
        eventually("a third call", || fixture.calls().len() == 3).await;
        assert_eq!(fixture.calls()[2].option("--limit-rate"), Some("150000"));
        fixture.progress(id, fixture.get(id).downloaded + 50_000).await;
        let speed = fixture.engine.stats().await.speed;
        assert!(speed > 0 && speed < 500_000, "{speed}");
        fixture.engine.remove(id, true).await.unwrap();
    });
}

#[test]
fn two_share_the_limit() {
    run(async {
        let fixture = Fixture::new().await;
        fixture.settings(|patch| patch.speed_limit = Some(400_000)).await;
        let first = fixture.add(long(&[])).await;
        fixture.progress(first, 100_000).await;
        let second = fixture.add(long(&[("n", "2")])).await;
        fixture.progress(second, 20_000).await;
        let rates = || -> Vec<u64> {
            let calls = fixture.calls();
            calls.iter().map(|call| call.option("--limit-rate").unwrap().parse().unwrap()).collect()
        };
        assert_eq!(rates()[..2], [400_000, 200_000]);
        // The first one has to give something back.
        eventually("a lower limit", || rates().len() == 3).await;
        assert_eq!(rates()[2], 200_000);
        for id in [first, second] {
            fixture.engine.remove(id, true).await.unwrap();
        }
    });
}

#[test]
fn cookies_only_if_the_site_insists() {
    run(async {
        let fixture = Fixture::new().await;
        let with_cookies = |request: &mut ldm_engine::types::AddRequest| {
            let cookies = vec![cookie("session", "topsecret")];
            request.media = Some(MediaRequest { cookies, ..MediaRequest::default() });
        };
        let id = fixture.request(video(&[]), with_cookies).await;
        fixture.completed(id).await;
        assert_eq!(fixture.calls().iter().map(Call::cookies).collect::<Vec<_>>(), [None]);

        let id = fixture.request(long(&[("needs", "login"), ("rate", "1500000")]), with_cookies).await;
        fixture.progress(id, 100_000).await;
        fixture.engine.pause(id).await.unwrap();
        fixture.engine.resume(id).await.unwrap();
        fixture.completed(id).await;
        let calls = fixture.calls();
        let cookies: Vec<bool> = calls.iter().map(|call| call.cookies().is_some()).collect();
        // The second time it is known that the site does.
        assert_eq!(cookies, [false, false, true, true]);
        assert!(calls[2].cookies().unwrap().contains(".fake.example\tTRUE\t/\tFALSE\t0\tsession\ttopsecret"));
        for call in &calls {
            assert!(!call.0["arguments"].to_string().contains("topsecret"));
            assert!(!call.0["environment"].to_string().contains("topsecret"));
        }
        eventually("the state", || {
            let texts = tree(&fixture.root.join("state"))
                .into_iter()
                .filter_map(|path| fs::read_to_string(path).ok());
            texts.into_iter().all(|text| !text.contains("topsecret"))
        })
        .await;

        let id = fixture.add(video(&[("needs", "login")])).await;
        assert_eq!(fixture.failed(id).await, "the site shows this only to adults who are logged in");
    });
}

#[test]
fn through_a_proxy() {
    run(async {
        let fixture = Fixture::new().await;
        let proxy = ProxySettings {
            mode: ProxyMode::Manual,
            url: "http://user:pass@proxy.example:8080".into(),
            bypass: vec!["local.example".into()],
        };
        fixture.settings(|patch| patch.proxy = Some(proxy)).await;
        let id = fixture.add(video(&[])).await;
        fixture.completed(id).await;
        let calls = fixture.calls();
        assert_eq!(calls[0].variable("https_proxy"), Some("http://user:pass@proxy.example:8080"));
        assert_eq!(calls[0].variable("no_proxy"), Some("localhost,127.0.0.1,::1,local.example"));
        assert!(!calls[0].0["arguments"].to_string().contains("pass@"));
        fixture
            .settings(|patch| {
                patch.proxy = Some(ProxySettings { mode: ProxyMode::None, ..Default::default() })
            })
            .await;
        let id = fixture.add(video(&[("n", "2")])).await;
        fixture.completed(id).await;
        assert_eq!(fixture.calls()[1].option("--proxy"), Some(""));
    });
}
