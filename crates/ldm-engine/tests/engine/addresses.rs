//! Hosts with several addresses. Apple systems have only one for themselves, so not there.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use ldm_engine::HttpTransport;
use ldm_testserver::{Etag, Handle, Resource, TestServer, content_for};

use crate::support::*;

/// A host with several addresses, and a server behind each of them.
async fn cdn<const N: usize>(
    connections: u32,
    resource: impl Fn(usize) -> Resource,
) -> (Fixture, [TestServer; N], [Handle; N]) {
    let addresses: [SocketAddr; N] =
        std::array::from_fn(|index| SocketAddr::from(([127, 0, 0, index as u8 + 1], 0)));
    let servers = addresses.map(|address| TestServer::bind(address).unwrap());
    let files = std::array::from_fn(|index| servers[index].mount("/a.bin", resource(index)));
    let addresses = std::array::from_fn::<_, N, _>(|index| {
        SocketAddr::from(([127, 0, 0, index as u8 + 1], servers[index].port()))
    });
    let hosts = HashMap::from([("cdn.test".to_owned(), addresses.to_vec())]);
    let settings = patch(|s| s.connections = Some(connections));
    let transport = Arc::new(HttpTransport::with_hosts(hosts));
    let t = Fixture::on(TestServer::start().await, transport, settings).await;
    (t, servers, files)
}

#[test]
fn slow_connections_move_to_a_better_address() {
    run_timed(async || {
        let content = content_for("/a.bin", 80 * MB);
        let (t, _servers, [_, fast]) =
            cdn(4, |index| Resource::new(content).throttle(if index == 0 { 100 * KB } else { 3 * MB })).await;
        let start = Instant::now();
        let id = t.add("http://cdn.test/a.bin").await;
        t.delivers(id, content).await;
        let elapsed = start.elapsed().as_secs_f64();
        // All connections at the first address would take 200 s, and two of them 13 s.
        assert!(elapsed < 11.0, "took {elapsed} s");
        assert_eq!(fast.active(), 0);
        assert!(fast.peak_connections() >= 3, "{} fast connections", fast.peak_connections());
    });
}

#[test]
fn an_address_that_does_not_answer() {
    run(async {
        let content = content_for("/a.bin", 12 * MB);
        let (t, servers, files) = cdn::<3>(6, |_| Resource::new(content).throttle(2 * MB)).await;
        let id = t.add("http://cdn.test/a.bin").await;
        t.progress(id, MB).await;
        servers[1].set_offline(true);
        t.delivers(id, content).await;
        assert!(files[0].sent() > 0 && files[2].sent() > 0);
    });
}

/// As with several servers behind one name that are not in step.
#[test]
fn an_address_with_another_version() {
    run(async {
        let content = content_for("/a.bin", 16 * MB);
        let (t, _servers, [first, other]) = cdn(4, |index| {
            let resource = Resource::new(content).throttle(2 * MB);
            if index == 0 { resource } else { resource.etag(Etag::Fixed("\"other\"".into())) }
        })
        .await;
        let id = t.add("http://cdn.test/a.bin").await;
        t.delivers(id, content).await;
        assert_little_waste(&first, 2 * MB);
        // What was on its way when the engine hung up.
        assert!(other.sent() < MB, "{} bytes", other.sent());
    });
}

#[test]
fn a_file_that_changes_at_all_addresses() {
    run(async {
        let content = content_for("/a.bin", 16 * MB);
        let (t, _servers, files) = cdn::<2>(4, |_| Resource::new(content).throttle(MB)).await;
        let id = t.add("http://cdn.test/a.bin").await;
        t.progress(id, 4 * MB).await;
        let new = ldm_testserver::Content::new(7, 16 * MB);
        for file in &files {
            file.replace(new);
            file.update(|resource| resource.throttle = 4 * MB);
            file.cut_connections();
        }
        t.delivers(id, new).await;
    });
}
