//! HTTP server that misbehaves on request, and proxies and an FTP server that do the same.
//!
//! ```no_run
//! # async fn example() {
//! use ldm_testserver::{Resource, TestServer, content_for};
//!
//! let server = TestServer::start().await;
//! let file = server.file("/a.bin", 10 << 20);
//! let slow = server.mount("/slow.bin", Resource::new(content_for("/slow.bin", 1 << 20)).throttle(100_000));
//! // ... download file.url() ...
//! file.content().assert_file("a.bin".as_ref());
//! assert!(file.peak_connections() <= 8);
//! slow.update(|resource| resource.throttle = 0);
//! # }
//! ```

mod auth;
mod content;
pub mod ftp;
mod http;
mod proxy;
mod resource;
mod server;
mod tls;
pub mod torrent;

pub use auth::{Scheme, ServerLogin};
pub use content::{Content, sha256_file};
pub use http::Request;
pub use proxy::{ProxyOptions, ProxyServer};
pub use resource::{Body, Etag, Failure, Fault, Framing, Hook, Overload, Ranges, Resource, Times};
pub use server::{Handle, Hit, TestServer, content_for};
pub use tls::{Authority, TlsFront};

use std::net::{Ipv4Addr, SocketAddr, TcpListener as StdListener};

use tokio::runtime::{Builder, Runtime};

/// On threads of its own, so that a server does not slow the test down.
fn new_runtime() -> Runtime {
    Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

/// On a free port, before there is a runtime. Becomes the listener of Tokio inside of one.
fn listen() -> (StdListener, SocketAddr) {
    let listener = StdListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    (listener, address)
}
