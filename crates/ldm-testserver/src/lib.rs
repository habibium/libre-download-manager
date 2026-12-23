//! HTTP server that misbehaves on request.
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

mod content;
mod http;
mod resource;
mod server;
pub mod torrent;

pub use content::{Content, sha256_file};
pub use http::Request;
pub use resource::{Body, Etag, Failure, Fault, Framing, Hook, Overload, Ranges, Resource, Times};
pub use server::{Handle, Hit, TestServer, content_for};
