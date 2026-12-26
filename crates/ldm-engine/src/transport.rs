//! The replaceable network layer.
//!
//! The engine only ever asks for "this URL, these headers, optionally this byte
//! range". The built-in implementation opens one HTTP/1.1 connection per
//! request; a platform such as iOS can plug in its own stack.

use std::fmt;
use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bytes::Bytes;
use ldm_types::ProxySettings;
use url::Url;

/// Name of a header in which a transport explains a refusal to the user. No server can send it.
pub const MESSAGE: &str = ":message";

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait Transport: Send + Sync + 'static {
    /// Sends a GET request, follows redirects and returns as soon as the final
    /// response headers are there. Simultaneous calls must use separate
    /// connections, otherwise segmenting a download gains nothing.
    fn get<'a>(&'a self, request: Request) -> BoxFuture<'a, Result<Response, TransportError>>;

    /// For all connections from now on. Transports that leave this to the system need not care.
    fn set_proxy(&self, _proxy: &ProxySettings) {}
}

/// `Debug` hides header values; keep it that way.
#[derive(Clone)]
pub struct Request {
    pub url: String,
    /// Complete list, including `Cookie` and `Range`. Credentials must not
    /// follow a redirect to another origin.
    pub headers: Vec<(String, String)>,
    pub route: Route,
}

/// How to get to the server, and which addresses to use if it has several.
#[derive(Debug, Clone, Default)]
pub struct Route {
    /// Refuse to connect to this computer or its own network, also after a redirect and through a
    /// proxy. Set for addresses that come from strangers.
    pub public_only: bool,
    /// The same, but only for redirects: whoever sends one must not choose a service in there.
    pub public_redirects: bool,
    /// The best one first.
    pub prefer: Vec<IpAddr>,
    /// Only if there is no other.
    pub avoid: Vec<IpAddr>,
    /// For the server at the address of the request, if it asks for them, and for nobody else.
    pub credentials: Option<Arc<Credentials>>,
}

/// A saved login. `Debug` hides it; keep it that way.
#[derive(Default)]
pub struct Credentials {
    pub username: String,
    pub password: String,
    /// They have been sent over an encrypted connection before, so nothing less will do.
    pub needs_encryption: bool,
    was_encrypted: AtomicBool,
}

impl Credentials {
    pub fn new(username: String, password: String) -> Self {
        Self { username, password, ..Self::default() }
    }

    pub(crate) fn may_be_sent(&self, is_encrypted: bool) -> bool {
        is_encrypted || !self.needs_encryption
    }

    pub(crate) fn is_sent(&self, is_encrypted: bool) {
        self.was_encrypted.fetch_or(is_encrypted, Ordering::Relaxed);
    }

    pub(crate) fn was_encrypted(&self) -> bool {
        self.was_encrypted.load(Ordering::Relaxed)
    }

    /// Why the server still says no.
    pub(crate) fn refusal(&self, url: &Url) -> String {
        match self.may_be_sent(url.scheme() == "https") {
            true => "the server refuses the name or password (401 Unauthorized)".to_owned(),
            false => "the saved password is only sent over a secure connection (401 Unauthorized)".to_owned(),
        }
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials").finish_non_exhaustive()
    }
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(name, _)| name.as_str()).collect();
        f.debug_struct("Request").field("url", &self.url).field("header_names", &names).finish()
    }
}

pub struct Response {
    pub status: u16,
    /// After redirects.
    pub url: String,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Body>,
    /// The answers that led here, in their order.
    pub redirects: Vec<Redirect>,
    /// Who has sent this, if the transport knows.
    pub address: Option<IpAddr>,
}

pub struct Redirect {
    /// The one that was asked for.
    pub url: String,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub address: Option<IpAddr>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    /// The whole body, for small answers. An error if it is longer than `limit`.
    pub async fn read_all(mut self, limit: usize) -> Result<Vec<u8>, TransportError> {
        let mut content = Vec::new();
        while let Some(chunk) = self.body.chunk().await? {
            if content.len() + chunk.len() > limit {
                let message = "the answer of the server is too long".to_owned();
                return Err(TransportError { message, transient: false, retry_after: None });
            }
            content.extend_from_slice(&chunk);
        }
        Ok(content)
    }
}

pub trait Body: Send {
    /// The next piece, at most a few hundred kilobytes, or `None` at the
    /// regular end. A connection that breaks early must yield an error.
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>>;
}

#[derive(Debug, Clone)]
pub struct TransportError {
    /// Shown to the user; must not contain credentials.
    pub message: String,
    /// Worth another attempt, optionally not before some time has passed.
    pub transient: bool,
    pub retry_after: Option<Duration>,
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for TransportError {}
