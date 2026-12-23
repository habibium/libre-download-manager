//! How many connections there are, and to which address of a server.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use ldm_engine::types::AddRequest;
use ldm_engine::{Engine, EngineConfig, HttpTransport, Timing};
use ldm_testserver::{Etag, Handle, Resource, TestServer, content_for};

use crate::support::*;

#[test]
fn no_more_connections_than_are_of_use() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(32))).await;
        let content = content_for("/a.bin", 60 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).bandwidth(8 * MB));
        let start = Instant::now();
        let id = t.add(file.url()).await;
        t.progress(id, 30 * MB).await;
        assert!(t.get(id).connections <= 5, "{} connections", t.get(id).connections);
        t.delivers(id, content).await;
        assert!(file.peak_connections() <= 9, "{} connections at most", file.peak_connections());
        assert!(file.hits().len() < 30, "{} requests", file.hits().len());
        let elapsed = start.elapsed().as_secs_f64();
        assert!(elapsed < 7.5 * 1.2, "took {elapsed} s instead of 7.5 s");
    });
}

#[test]
fn as_many_connections_as_the_server_needs() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(32))).await;
        let content = content_for("/a.bin", 60 * MB);
        let file = t.server.mount("/a.bin", Resource::new(content).throttle(300 * KB));
        let id = t.add(file.url()).await;
        t.wait(id, "32 connections", |info| info.connections == 32).await;
        assert!(t.get(id).downloaded < 30 * MB);
        assert_eq!(file.peak_connections(), 32);
    });
}

#[test]
fn a_connection_that_falls_silent_near_the_end() {
    run(async {
        let root = new_root();
        let server = TestServer::start().await;
        // With the patience of the real engine, which gives a silent connection up after 30 s.
        let config = EngineConfig { timing: Timing::default(), ..config(&root) };
        let engine = Engine::open(config).await.unwrap();
        engine.update_settings(patch(|s| s.connections = Some(4))).await.unwrap();
        let content = content_for("/a.bin", 8 * MB);
        let requests = AtomicUsize::new(0);
        let resource = Resource::new(content).throttle(2 * MB).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) == 2 {
                *resource = resource.clone().stall_after(1500 * KB, 1);
            }
        });
        let file = server.mount("/a.bin", resource);
        let start = Instant::now();
        let id = engine.add(AddRequest::new(file.url())).await.unwrap().id;
        content.assert_file(&completed(&engine, id).await.path());
        let elapsed = start.elapsed().as_secs_f64();
        assert!(elapsed < 4.5, "took {elapsed} s instead of 1 s without the silence");
    });
}

/// Apple systems have no other address than 127.0.0.1 for themselves.
#[cfg(not(target_vendor = "apple"))]
mod addresses {
    use super::*;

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
        run(async {
            let content = content_for("/a.bin", 80 * MB);
            let (t, _servers, [_, fast]) =
                cdn(4, |index| Resource::new(content).throttle(if index == 0 { 100 * KB } else { 3 * MB }))
                    .await;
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
}

/// Nobody divides the little that a slow connection has left at the end.
#[test]
fn the_last_bytes_do_not_wait_for_a_slow_connection() {
    run(async {
        let t = Fixture::with(patch(|s| s.connections = Some(4))).await;
        let content = content_for("/a.bin", 12 * MB);
        let requests = AtomicUsize::new(0);
        let resource = Resource::new(content).throttle(3 * MB).hook(move |_, resource| {
            if requests.fetch_add(1, Ordering::SeqCst) == 1 {
                resource.throttle = 15 * KB;
            }
        });
        let file = t.server.mount("/a.bin", resource);
        let start = Instant::now();
        let id = t.add(file.url()).await;
        t.delivers(id, content).await;
        assert!(start.elapsed().as_secs_f64() < 4.0, "{:?} instead of 1.3 s", start.elapsed());
    });
}
