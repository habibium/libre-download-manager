//! Servers that only a proxy can reach, because nobody else knows their names.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use ldm_engine::types::{ProxyMode, ProxySettings};
use ldm_engine::{HttpTransport, Request, Route, Transport};
use ldm_testserver::ftp::{FtpOptions, FtpServer};
use ldm_testserver::{ProxyOptions, ProxyServer, Resource, Scheme, ServerLogin, TestServer, content_for};

use crate::support::*;

fn through(url: String) -> ProxySettings {
    ProxySettings { mode: ProxyMode::Manual, url, bypass: vec!["direct.test".into()] }
}

fn proxy(server: &TestServer, change: impl FnOnce(&mut ProxyOptions)) -> ProxyServer {
    let mut options = ProxyOptions::default();
    options.hosts.insert("files.test:80".into(), server.address());
    change(&mut options);
    ProxyServer::start(options)
}

#[test]
fn all_kinds_of_proxies() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 6 * MB);
        t.server.mount("/a.bin", Resource::new(content).throttle(6 * MB));
        let http = proxy(&t.server, |_| {});
        let socks = proxy(&t.server, |o| o.is_socks = true);
        for (url, proxy, asked) in [
            (format!("http://127.0.0.1:{}", http.port()), &http, "GET http://files.test/a.bin"),
            (format!("socks5h://127.0.0.1:{}", socks.port()), &socks, "SOCKS files.test:80"),
        ] {
            t.engine.update_settings(patch(|s| s.proxy = Some(through(url)))).await.unwrap();
            let id = t.add("http://files.test/a.bin").await;
            t.delivers(id, content).await;
            let all = proxy.asked();
            assert!(all.len() > 1 && all.iter().all(|one| one == asked), "{all:?}");
        }
        assert!(t.server.hits().iter().all(|hit| hit.header("host") == Some("files.test")));
    });
}

#[test]
fn logins_of_proxies() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", MB);
        t.server.mount("/a.bin", Resource::new(content));
        for (is_socks, scheme) in [
            (false, Scheme::Basic),
            (false, Scheme::DigestMd5),
            (false, Scheme::DigestSha256),
            (true, Scheme::Basic),
        ] {
            let login = ServerLogin::new("me", "top secret", scheme);
            let proxy = proxy(&t.server, |o| (o.is_socks, o.login) = (is_socks, Some(login)));
            let kind = if is_socks { "socks5h" } else { "http" };
            for (login, message) in [
                ("", Some("wants a name and a password")),
                ("me:topwrong@", Some("refuses the name or password")),
                ("me:top%20secret@", None),
            ] {
                let settings = through(format!("{kind}://{login}127.0.0.1:{}", proxy.port()));
                t.engine.update_settings(patch(|s| s.proxy = Some(settings))).await.unwrap();
                let id = t.add("http://files.test/a.bin").await;
                match message {
                    Some(message) => {
                        let error = t.failed(id).await.error.unwrap();
                        assert!(error.contains(message) && !error.contains("topwrong"), "{error}");
                    }
                    None => drop(t.delivers(id, content).await),
                }
            }
            // The password did not go over the wire in another way than the proxy has asked for.
            let sent = proxy.logins();
            assert!(
                is_socks || sent.iter().all(|sent| sent.starts_with("Basic") == (scheme == Scheme::Basic))
            );
        }
        let sent = |hit: &ldm_testserver::Hit| hit.header("proxy-authorization").is_some();
        assert!(!t.server.hits().iter().any(sent), "the server has seen the login of the proxy");
    });
}

#[test]
fn a_change_counts_at_once_and_exceptions_hold() {
    run(async {
        let hosts = |server: &TestServer| {
            ["files.test", "direct.test", "sub.direct.test"]
                .map(|name| (name.to_owned(), vec![server.address()]))
                .into_iter()
                .collect::<HashMap<String, Vec<SocketAddr>>>()
        };
        let server = TestServer::start().await;
        let transport = Arc::new(HttpTransport::with_hosts(hosts(&server)));
        let content = content_for("/a.bin", 100 * KB);
        server.mount("/a.bin", Resource::new(content));
        let proxy = proxy(&server, |_| {});
        let t = Fixture::on(server, transport, patch(|_| {})).await;
        let settings = through(format!("127.0.0.1:{}", proxy.port()));
        let none = ProxySettings { mode: ProxyMode::None, ..settings.clone() };
        let mut expected = 0;
        for (host, settings, is_asked) in [
            ("files.test", none.clone(), false),
            ("files.test", settings.clone(), true),
            ("direct.test", settings.clone(), false),
            ("sub.direct.test", settings.clone(), false),
            ("127.0.0.1", settings.clone(), false),
            ("files.test", none, false),
            ("files.test", settings, true),
        ] {
            t.engine.update_settings(patch(|s| s.proxy = Some(settings))).await.unwrap();
            let port = if host == "127.0.0.1" { format!(":{}", t.server.port()) } else { String::new() };
            let id = t.add(format!("http://{host}{port}/a.bin")).await;
            t.delivers(id, content).await;
            expected += usize::from(is_asked);
            assert_eq!(proxy.asked().len(), expected, "{host}");
        }
    });
}

#[test]
fn wrong_addresses_are_refused() {
    run(async {
        let t = Fixture::new().await;
        for url in ["", "nonsense://x", "socks4://127.0.0.1:1", "http://me:topsecret@"] {
            let change = patch(|s| s.proxy = Some(through(url.into())));
            let error = t.engine.update_settings(change).await.unwrap_err().to_string();
            assert!(!error.contains("topsecret"), "{error}");
        }
        assert_eq!(t.engine.settings().proxy, ProxySettings::default());
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let change = patch(|s| {
            s.proxy = Some(through(format!("http://127.0.0.1:{closed}")));
            s.max_retries = Some(0);
        });
        t.engine.update_settings(change).await.unwrap();
        let id = t.add("http://files.test/a.bin").await;
        let error = t.failed(id).await.error.unwrap();
        assert!(error.contains("the proxy cannot be reached"), "{error}");
    });
}

#[test]
fn ftp_through_proxies() {
    run(async {
        let t = Fixture::new().await;
        let ftp = FtpServer::start(FtpOptions { throttle: 6 * MB, ..FtpOptions::default() });
        let content = content_for("/a.bin", 4 * MB);
        ftp.file("/a.bin", content);
        let hosts = |options: &mut ProxyOptions| {
            // All ports, since those for the files are not known before.
            options.hosts.insert("ftp.test".into(), ([127, 0, 0, 1], 0).into());
        };
        let address = format!("ftp://ftp.test:{}/a.bin", ftp.port());
        let http = proxy(&t.server, hosts);
        let socks = proxy(&t.server, |o| {
            hosts(o);
            o.is_socks = true;
        });
        for (url, proxy) in [
            (format!("http://127.0.0.1:{}", http.port()), &http),
            (format!("socks5h://127.0.0.1:{}", socks.port()), &socks),
        ] {
            t.engine.update_settings(patch(|s| s.proxy = Some(through(url)))).await.unwrap();
            let id = t.add(address.clone()).await;
            t.delivers(id, content).await;
            let asked = proxy.asked();
            // The files come from the same server as the answers.
            assert!(asked.len() > 1 && asked.iter().all(|one| one.contains(" ftp.test:")), "{asked:?}");
        }
    });
}

/// Many proxies of companies only talk to FTP servers themselves.
#[test]
fn a_proxy_that_fetches_from_ftp_itself() {
    run(async {
        let t = Fixture::new().await;
        let content = content_for("/a.bin", 2 * MB);
        t.server.mount("/a.bin", Resource::new(content));
        let proxy = proxy(&t.server, |o| {
            o.hosts.insert("ftp.test:21".into(), t.server.address());
            o.refuses_connect = true;
        });
        let settings = through(format!("http://127.0.0.1:{}", proxy.port()));
        t.engine.update_settings(patch(|s| s.proxy = Some(settings))).await.unwrap();
        let id = t.add("ftp://ftp.test/a.bin").await;
        t.delivers(id, content).await;
        assert!(proxy.asked().contains(&"GET ftp://ftp.test/a.bin".to_owned()), "{:?}", proxy.asked());
    });
}

/// A stranger must not send us to servers in the network of the proxy, which is mostly our own.
#[test]
fn strangers_stay_outside_behind_a_proxy() {
    run(async {
        let server = TestServer::start().await;
        server.file("/a.bin", KB);
        // The name leads into the own network, whoever looks it up.
        let hosts = HashMap::from([
            ("inside.test".to_owned(), vec![SocketAddr::from(([192, 168, 1, 1], 80))]),
            ("outside.test".to_owned(), vec![SocketAddr::from(([93, 184, 215, 14], 80))]),
        ]);
        let transport = HttpTransport::with_hosts(hosts);
        let get = async |url: &str, public_only: bool, public_redirects: bool| {
            let route = Route { public_only, public_redirects, ..Route::default() };
            transport.get(Request { url: url.into(), headers: Vec::new(), route }).await
        };
        let known = |options: &mut ProxyOptions| {
            for name in ["inside.test:80", "93.184.215.14:80", "192.168.1.1:80"] {
                options.hosts.insert(name.into(), server.address());
            }
        };
        server.mount("/to-inside", Resource::redirect(302, "http://inside.test/a.bin"));
        for (kind, is_socks) in [("http", false), ("socks5", true), ("socks5h", true)] {
            let proxy = proxy(&server, |o| {
                known(o);
                o.is_socks = is_socks;
            });
            transport.set_proxy(&through(format!("{kind}://127.0.0.1:{}", proxy.port())));
            let error = get("http://inside.test/a.bin", true, false).await.err().expect(kind);
            assert!(!error.transient, "{error}");
            assert!(proxy.asked().is_empty(), "{:?}", proxy.asked());
            let outside = get("http://outside.test/a.bin", true, false).await;
            match kind {
                // Nobody can tell where that would lead.
                "socks5h" => assert!(outside.err().unwrap().message.contains("looks up names itself")),
                _ => {
                    assert_eq!(outside.unwrap().status, 200);
                    // The address that was judged, and not the name, which could lead elsewhere there.
                    assert!(
                        proxy.asked().iter().all(|one| one.ends_with(" 93.184.215.14:80")),
                        "{:?}",
                        proxy.asked()
                    );
                }
            }
            let port = server.port();
            let redirect = get(&format!("http://127.0.0.1:{port}/to-inside"), false, true).await;
            assert!(redirect.is_err(), "{kind}");
            assert!(!proxy.asked().iter().any(|one| one.contains("inside") || one.contains("192.168")));
        }
    });
}
