//! Small documents about a file. Requests for them carry nothing about the user or the download.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::timeout;

use crate::Timing;
use crate::source::{Source, transient};
use crate::transport::{Response, Transport, TransportError};

const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub(crate) struct Fetcher {
    pub transport: Arc<dyn Transport>,
    pub timing: Timing,
    /// Stay away from this computer and its network, because strangers choose the addresses.
    pub public_only: bool,
}

pub(crate) struct Answer {
    pub status: u16,
    headers: Vec<(String, String)>,
    /// See [`is_authentic`].
    pub is_authentic: bool,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

/// It came over HTTPS all the way, so nobody but the server can have made it up.
pub(crate) fn is_authentic(response: &Response) -> bool {
    let steps = response.redirects.iter().map(|redirect| &redirect.url);
    steps.chain([&response.url]).all(|url| url.starts_with("https:"))
}

impl Fetcher {
    pub fn source(&self, url: &str, headers: &[(&str, &str)]) -> Source {
        let headers = headers.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        Source::of_stranger(
            self.transport.clone(),
            url.to_owned(),
            headers,
            self.timing.clone(),
            self.public_only,
        )
    }

    pub async fn fetch(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        limit: usize,
    ) -> Result<Answer, TransportError> {
        let source = self.source(url, headers);
        let answer = async {
            let mut response = source.get(None, None).await?;
            let body = read(&mut response, limit).await?;
            let is_authentic = is_authentic(&response);
            Ok(Answer { status: response.status, headers: response.headers, is_authentic, body })
        };
        timeout(PATIENCE, answer).await.unwrap_or_else(|_| Err(transient("the server does not respond")))
    }
}

/// The whole body, or an error if it is longer than `limit`.
pub(crate) async fn read(response: &mut Response, limit: usize) -> Result<Vec<u8>, TransportError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.body.chunk().await? {
        if body.len() + chunk.len() > limit {
            return Err(transient("the answer is too long"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
