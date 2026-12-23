//! Test servers that appear as hosts on the internet, with names, HTTPS and public addresses.

use std::net::IpAddr;
use std::sync::Arc;

use ldm_engine::types::{DownloadId, SettingsPatch, Source, SourceState};
use ldm_engine::{BoxFuture, HttpTransport, Request, Response, Transport, TransportError};
use ldm_testserver::{Content, Handle, Resource, TestServer};

use crate::support::*;

pub const PUBLIC: &str = "93.184.215.14";
pub const PRIVATE: &str = "192.168.1.1";

pub struct Host {
    pub name: &'static str,
    address: IpAddr,
    pub server: TestServer,
}

impl Host {
    pub fn url(&self, path: &str) -> String {
        format!("https://{}{path}", self.name)
    }

    /// For a `Location`, which the real transport follows by itself.
    fn plain(&self) -> String {
        format!("http://127.0.0.1:{}", self.server.port())
    }
}

/// Sends requests for `https://name` to the server of that name. Those for a server without one
/// go there directly.
struct Names(Vec<(String, String, IpAddr)>, HttpTransport);

impl Transport for Names {
    fn get<'a>(&'a self, mut request: Request) -> BoxFuture<'a, Result<Response, TransportError>> {
        Box::pin(async move {
            let host = self.0.iter().find(|(name, ..)| request.url.starts_with(&format!("{name}/")));
            if request.url.starts_with("http://127.0.0.1:") {
                return self.1.get(request).await;
            }
            let Some((name, plain, address)) = host else {
                let message = format!("nobody knows {}", request.url);
                return Err(TransportError { message, transient: true, retry_after: None });
            };
            request.url = request.url.replacen(name, plain, 1);
            // The real transport sees 127.0.0.1 and refuses if that is not wanted.
            request.route.public_only &= address.to_string() == PRIVATE;
            let mut response = self.1.get(request).await?;
            let rename = |url: &mut String, address: &mut Option<IpAddr>| {
                let host = self.0.iter().find(|(_, plain, _)| url.starts_with(&format!("{plain}/")));
                if let Some((name, plain, public)) = host {
                    *url = url.replacen(plain, name, 1);
                    *address = Some(*public);
                }
            };
            rename(&mut response.url, &mut response.address);
            for redirect in &mut response.redirects {
                rename(&mut redirect.url, &mut redirect.address);
            }
            Ok(response)
        })
    }
}

/// An engine that only knows these hosts. The names of private ones begin with `private.`.
pub async fn network<const N: usize>(
    names: [&'static str; N],
    settings: SettingsPatch,
) -> (Fixture, [Host; N]) {
    let hosts = names.map(|name| {
        let address = if name.starts_with("private.") { PRIVATE } else { PUBLIC };
        Host { name, address: address.parse().unwrap(), server: TestServer::start_blocking() }
    });
    let known = hosts.iter().map(|host| (host.url(""), host.plain(), host.address)).collect();
    let transport = Arc::new(Names(known, HttpTransport::new()));
    (Fixture::on(TestServer::start().await, transport, settings).await, hosts)
}

impl Host {
    pub fn redirect_to(&self, path: &str) -> Resource {
        Resource::redirect(302, format!("{}{path}", self.plain()))
    }
}

impl Fixture {
    pub fn source(&self, id: DownloadId, host: &str) -> Source {
        let sources = self.engine.details(id).unwrap().sources;
        let source = sources.iter().find(|source| source.host == host);
        source.unwrap_or_else(|| panic!("no {host} among {sources:#?}")).clone()
    }

    pub async fn refused(&self, id: DownloadId, host: &str) -> String {
        eventually(&format!("the refusal of {host}"), || {
            self.engine.details(id).unwrap().sources.iter().any(|source| {
                source.host == host && source.state == SourceState::Failed && source.note.is_some()
            })
        })
        .await;
        self.source(id, host).note.unwrap()
    }
}

/// Everything about a request that could tell who sends it.
pub fn assert_anonymous(file: &Handle) {
    let harmless =
        ["host", "user-agent", "accept", "accept-encoding", "range", "if-range", "x-github-api-version"];
    for hit in file.hits() {
        for (name, value) in &hit.request.headers {
            assert!(harmless.contains(&name.to_ascii_lowercase().as_str()), "{name} was sent");
            assert!(name != "User-Agent" || value.starts_with("LibreDownloadManager/"), "{value}");
        }
    }
}

pub fn shares(t: &Fixture, id: DownloadId, content: Content) -> Vec<u64> {
    let shares: Vec<u64> =
        t.engine.details(id).unwrap().sources.iter().map(|source| source.downloaded).collect();
    assert_eq!(shares.iter().sum::<u64>(), content.size, "{shares:?}");
    shares
}
