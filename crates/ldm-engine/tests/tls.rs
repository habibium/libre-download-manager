//! Encrypted connections, with an authority that only this process trusts.

#![cfg(target_os = "linux")]

#[path = "engine/support.rs"]
#[allow(dead_code)]
mod support;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use ldm_engine::HttpTransport;
use ldm_engine::types::{ProxyMode, ProxySettings};
use ldm_testserver::ftp::{FtpOptions, FtpServer};
use ldm_testserver::{
    Authority, ProxyOptions, ProxyServer, Resource, Scheme, ServerLogin, TestServer, TlsFront, content_for,
};
use support::*;

/// Set before the first connection of any test, because the system's certificates are read then.
static AUTHORITY: LazyLock<Authority> = LazyLock::new(|| {
    let authority = Authority::new();
    // Statics are never dropped, so it must not be in a folder that nobody cleans up.
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let file = folder.join(format!("authority-{}.pem", std::process::id()));
    authority.write_to(&file);
    // SAFETY: nothing else in this process reads or writes the environment before this is done, since
    // every test begins here.
    unsafe {
        std::env::set_var("SSL_CERT_FILE", &file);
        std::env::remove_var("SSL_CERT_DIR");
    }
    authority
});

fn encrypted(name: &str, change: impl FnOnce(&mut FtpOptions)) -> FtpServer {
    let mut options = FtpOptions { tls: Some(AUTHORITY.server(&[name])), ..FtpOptions::default() };
    change(&mut options);
    FtpServer::start(options)
}

#[test]
fn ftp_that_turns_to_encryption() {
    let _ = &*AUTHORITY;
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(3))).await;
        let ftp = encrypted("127.0.0.1", |o| o.throttle = 4 * MB);
        let content = content_for("/a.bin", 6 * MB);
        ftp.file("/a.bin", content);
        let id = t.add(ftp.url("/a.bin").replace("ftp://", "ftps://")).await;
        t.delivers(id, content).await;
        assert!(ftp.commands().iter().any(|command| command == "PROT P"));
        assert_eq!(ftp.strangers(), 0, "connections for files that do not continue the session");

        // Nobody falls back to the clear.
        let plain = FtpServer::start(FtpOptions::default());
        plain.file("/a.bin", content);
        let id = t.add(plain.url("/a.bin").replace("ftp://", "ftps://")).await;
        let error = t.failed(id).await.error.unwrap();
        assert!(error.contains("no secure connection"), "{error}");
        assert_eq!(plain.count("USER"), 0);
    });
}

#[test]
fn certificates_have_to_be_right() {
    let _ = &*AUTHORITY;
    run(async {
        let t = Fixture::with(patch(|s| s.max_retries = Some(0))).await;
        let content = content_for("/a.bin", KB);
        let foreign = Authority::new();
        for (ftp, message) in [
            (encrypted("other.example", |_| {}), "does not belong to"),
            (encrypted("", |o| o.tls = Some(foreign.server(&["127.0.0.1"]))), "is not trusted"),
        ] {
            ftp.file("/a.bin", content);
            let id = t.add(ftp.url("/a.bin").replace("ftp://", "ftps://")).await;
            let error = t.failed(id).await.error.unwrap();
            assert!(error.contains(message), "{error}");
            assert_eq!(ftp.count("USER"), 0);
        }
    });
}

#[test]
fn a_proxy_over_tls() {
    let _ = &*AUTHORITY;
    run(async {
        let server = TestServer::start().await;
        let content = content_for("/a.bin", 3 * MB);
        server.mount("/a.bin", Resource::new(content).throttle(6 * MB));
        let front = TlsFront::start(AUTHORITY.server(&["files.test"]), server.address());
        let proxy = ProxyServer::start(ProxyOptions {
            tls: Some(AUTHORITY.server(&["127.0.0.1"])),
            login: Some(ServerLogin::new("me", "secret", Scheme::DigestSha256)),
            hosts: HashMap::from([
                ("files.test:443".to_owned(), front.address()),
                ("files.test:80".to_owned(), server.address()),
            ]),
            ..ProxyOptions::default()
        });
        let settings = ProxySettings {
            mode: ProxyMode::Manual,
            url: format!("https://me:secret@127.0.0.1:{}", proxy.port()),
            bypass: Vec::new(),
        };
        let t =
            Fixture::on(server, Arc::new(HttpTransport::new()), patch(|s| s.proxy = Some(settings))).await;
        for (scheme, asked) in [("https", "CONNECT files.test:443"), ("http", "GET http://files.test/a.bin")]
        {
            let id = t.add(format!("{scheme}://files.test/a.bin")).await;
            t.delivers(id, content).await;
            assert!(proxy.asked().contains(&asked.to_owned()), "{:?}", proxy.asked());
        }
    });
}

#[test]
fn a_password_that_was_encrypted_once_is_never_sent_in_the_clear() {
    let _ = &*AUTHORITY;
    run(async {
        let mut t = Fixture::new().await;
        let content = content_for("/a.bin", KB);
        let login = ServerLogin::new("me", "secret", Scheme::Basic);
        let file = t.server.mount("/a.bin", Resource::new(content).login(login));
        let front = TlsFront::start(AUTHORITY.server(&["127.0.0.1"]), t.server.address());
        // The same host and port, as after an attack on the network.
        let host = format!("127.0.0.1:{}", front.address().port());
        t.engine.set_login(&host, "me".into(), "secret".into()).await.unwrap();
        let id = t.add(format!("https://{host}/a.bin")).await;
        t.delivers(id, content).await;
        t.restart().await;

        let port = front.address().port();
        drop(front);
        let plain = loop {
            match TestServer::bind(([127, 0, 0, 1], port).into()) {
                Ok(server) => break server,
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
            }
        };
        plain.mount("/a.bin", file.resource());
        let id = t.add(format!("http://{host}/a.bin")).await;
        let error = t.failed(id).await.error.unwrap();
        assert!(error.contains("only sent over a secure connection"), "{error}");
        assert!(plain.hits().iter().all(|hit| hit.header("authorization").is_none()));
    });
}
