//! A foreign network stack, as a phone would plug it in.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use ldm_engine::types::AddRequest;
use ldm_engine::{Body, BoxFuture, Engine, Request, Response, Transport, TransportError};
use ldm_testserver::{Content, content_for};

use crate::support::*;

struct Memory {
    content: Content,
    /// Handed out before the first success.
    errors: Mutex<Vec<TransportError>>,
    requests: AtomicUsize,
}

impl Transport for Memory {
    fn get<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<Response, TransportError>> {
        Box::pin(async move {
            self.requests.fetch_add(1, Ordering::SeqCst);
            if let Some(error) = self.errors.lock().unwrap().pop() {
                return Err(error);
            }
            let size = self.content.size;
            let range = request.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("range"));
            let (start, end) = range.map_or((0, size), |(_, value)| {
                let (first, last) = value.strip_prefix("bytes=").unwrap().split_once('-').unwrap();
                (first.parse().unwrap(), last.parse::<u64>().map_or(size, |last| last + 1))
            });
            let mut headers = vec![
                ("content-length".into(), (end - start).to_string()),
                ("etag".into(), "\"1\"".into()),
                ("accept-ranges".into(), "bytes".into()),
            ];
            if range.is_some() {
                headers.push(("content-range".into(), format!("bytes {start}-{}/{size}", end - 1)));
            }
            Ok(Response {
                status: if range.is_some() { 206 } else { 200 },
                url: request.url,
                headers,
                body: Box::new(Piece { content: self.content, position: start, end }),
                redirects: Vec::new(),
                address: None,
            })
        })
    }
}

struct Piece {
    content: Content,
    position: u64,
    end: u64,
}

impl Body for Piece {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async {
            // Real transports always take a moment.
            tokio::time::sleep(Duration::from_millis(1)).await;
            let slice = self.content.slice(self.position);
            let slice = &slice[..slice.len().min((self.end - self.position) as usize)];
            self.position += slice.len() as u64;
            Ok((!slice.is_empty()).then(|| Bytes::from_static(slice)))
        })
    }
}

async fn open(errors: Vec<TransportError>) -> (Engine, Arc<Memory>) {
    let root = new_root();
    let transport = Arc::new(Memory {
        content: content_for("/a.bin", 8 * MB),
        errors: errors.into(),
        requests: AtomicUsize::new(0),
    });
    let engine = Engine::open_with_transport(config(&root), transport.clone()).await.unwrap();
    (engine, transport)
}

fn error(transient: bool, retry_after: Option<Duration>) -> TransportError {
    TransportError { message: "the network is on fire".into(), transient, retry_after }
}

#[test]
fn a_custom_transport_is_used_for_everything() {
    run(async {
        let (engine, transport) = open(Vec::new()).await;
        let id = engine.add(AddRequest::new("https://example.com/a.bin")).await.unwrap().id;
        transport.content.assert_file(&completed(&engine, id).await.path());
    });
}

#[test]
fn transient_errors_are_retried_no_sooner_than_asked() {
    run(async {
        let errors = vec![error(true, Some(Duration::from_secs(1))), error(true, None)];
        let (engine, transport) = open(errors).await;
        let start = Instant::now();
        let id = engine.add(AddRequest::new("https://example.com/a.bin")).await.unwrap().id;
        transport.content.assert_file(&completed(&engine, id).await.path());
        assert!(start.elapsed() >= Duration::from_secs(1));
    });
}

#[test]
fn other_errors_are_final() {
    run(async {
        let (engine, transport) = open(vec![error(false, None)]).await;
        let id = engine.add(AddRequest::new("https://example.com/a.bin")).await.unwrap().id;
        let info = wait_on(&engine, id, "an end", |info| info.state.is_finished()).await;
        assert_eq!(info.error.as_deref(), Some("the network is on fire"));
        assert_eq!(transport.requests.load(Ordering::SeqCst), 1);
    });
}
