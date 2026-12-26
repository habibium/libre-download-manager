//! What a URL serves and how it misbehaves.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::auth::ServerLogin;
use crate::content::Content;
use crate::http::{Request, http_date};

/// 2025-01-01, far enough in the past to count as a strong validator.
const LAST_MODIFIED: u64 = 1_735_689_600;

#[derive(Clone)]
pub enum Body {
    Generated(Content),
    Bytes(Arc<[u8]>),
}

impl Body {
    pub fn len(&self) -> u64 {
        match self {
            Self::Generated(content) => content.size,
            Self::Bytes(bytes) => bytes.len() as u64,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn slice(&self, offset: u64) -> &[u8] {
        match self {
            Self::Generated(content) => content.slice(offset),
            Self::Bytes(bytes) => &bytes[(offset as usize).min(bytes.len())..],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ranges {
    Yes,
    /// `Accept-Ranges: none`, answers 200.
    No,
    /// `Accept-Ranges: bytes`, but answers 200 all the same.
    Ignored,
    /// 206 with a range that starts this many bytes too early.
    Shifted(u64),
    /// 206 without `Content-Range`.
    Unlabelled,
    /// 206 that claims this total length.
    WrongTotal(u64),
    /// Correct, but at most this many bytes per response.
    Capped(u64),
    /// Correct, but `Content-Range` ends in `/*`.
    UnknownTotal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Length,
    Chunked,
    UntilClose,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Etag {
    /// Derived from the content, so it changes when the content is replaced.
    Strong,
    Weak,
    None,
    /// The complete header value.
    Fixed(String),
}

/// How often a fault still happens. Clones share the count.
#[derive(Clone)]
pub struct Times(Arc<AtomicU32>);

impl Times {
    pub fn always() -> Self {
        Self::exactly(u32::MAX)
    }

    pub fn exactly(times: u32) -> Self {
        Self(Arc::new(AtomicU32::new(times)))
    }

    pub fn left(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
    }

    pub(crate) fn take(&self) -> bool {
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| match left {
                0 => None,
                u32::MAX => Some(u32::MAX),
                left => Some(left - 1),
            })
            .is_ok()
    }
}

impl From<u32> for Times {
    fn from(times: u32) -> Self {
        Self::exactly(times)
    }
}

/// Something that happens after `after` bytes of a response body.
#[derive(Clone)]
pub struct Fault {
    pub after: u64,
    pub times: Times,
}

#[derive(Clone)]
pub struct Failure {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub times: Times,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overload {
    Unavailable,
    Close,
}

/// Runs for every request and may change the resource for this one response.
pub type Hook = Arc<dyn Fn(&Request, &mut Resource) + Send + Sync>;

#[derive(Clone)]
pub struct Resource {
    pub body: Body,
    pub content_type: String,
    pub ranges: Ranges,
    pub framing: Framing,
    pub etag: Etag,
    /// Unix seconds.
    pub last_modified: Option<u64>,
    /// Bytes per second and connection; `0` means unlimited.
    pub throttle: u64,
    /// Bytes per second over all connections; `0` means unlimited.
    pub bandwidth: u64,
    /// These bytes of the file arrive wrong, with everything else as it should be.
    pub damage: Option<Range<u64>>,
    /// Time before the response headers.
    pub delay: Duration,
    /// Closes the connection in the middle of the body.
    pub drop_after: Option<Fault>,
    /// Resets instead of closing in an orderly way. The client may then lose
    /// bytes that it had already received.
    pub drop_with_reset: bool,
    /// Stops sending but keeps the connection open.
    pub stall_after: Option<Fault>,
    /// Closes the connection instead of answering.
    pub hang_up: Option<Times>,
    pub failure: Option<Failure>,
    pub max_connections: Option<u32>,
    pub overload: Overload,
    /// Whether a range request for an empty file yields 416 instead of 200.
    pub empty_is_416: bool,
    /// Headers without which the answer is 403. For `Cookie`, one pair of many suffices.
    pub required: Vec<(String, String)>,
    /// Asks for it with 401.
    pub login: Option<ServerLogin>,
    /// After so many requests, the address does not work any more and yields this status.
    pub expiry: Option<(Times, u16)>,
    pub method: Option<&'static str>,
    /// Status and `Location`.
    pub redirect: Option<(u16, String)>,
    /// Raw header value, not necessarily valid.
    pub content_disposition: Option<Vec<u8>>,
    /// Compresses if the client accepts gzip.
    pub gzip: bool,
    pub headers: Vec<(String, String)>,
    pub hook: Option<Hook>,
}

impl Resource {
    pub fn new(content: Content) -> Self {
        Self::with_body(Body::Generated(content), "application/octet-stream")
    }

    pub fn html(page: impl Into<String>) -> Self {
        let mut resource =
            Self::with_body(Body::Bytes(page.into().into_bytes().into()), "text/html; charset=utf-8");
        resource.etag = Etag::None;
        resource.last_modified = None;
        resource
    }

    /// Describes a file of this name and where else to find it, as in RFC 5854.
    pub fn metalink(name: &str, content: Content, urls: &[String]) -> Self {
        let urls = urls.iter().enumerate().map(|(index, url)| {
            format!("    <url priority=\"{}\">{}</url>\n", index + 1, url.replace('&', "&amp;"))
        });
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <metalink xmlns=\"urn:ietf:params:xml:ns:metalink\">\n  <file name=\"{name}\">\n    \
             <size>{}</size>\n    <hash type=\"sha-256\">{}</hash>\n{}  </file>\n</metalink>\n",
            content.size,
            content.sha256(),
            urls.collect::<String>(),
        );
        Self::html(text).content_type("application/metalink4+xml")
    }

    pub fn redirect(status: u16, location: impl Into<String>) -> Self {
        let mut resource = Self::html("moved\n");
        resource.redirect = Some((status, location.into()));
        resource
    }

    fn with_body(body: Body, content_type: &str) -> Self {
        Self {
            body,
            content_type: content_type.into(),
            ranges: Ranges::Yes,
            framing: Framing::Length,
            etag: Etag::Strong,
            last_modified: Some(LAST_MODIFIED),
            throttle: 0,
            bandwidth: 0,
            damage: None,
            delay: Duration::ZERO,
            drop_after: None,
            drop_with_reset: false,
            stall_after: None,
            hang_up: None,
            failure: None,
            max_connections: None,
            overload: Overload::Unavailable,
            empty_is_416: true,
            required: Vec::new(),
            login: None,
            expiry: None,
            method: None,
            redirect: None,
            content_disposition: None,
            gzip: false,
            headers: Vec::new(),
            hook: None,
        }
    }

    pub fn ranges(mut self, ranges: Ranges) -> Self {
        self.ranges = ranges;
        self
    }

    /// No announced length; such servers cannot serve ranges either.
    pub fn unknown_length(mut self, framing: Framing) -> Self {
        self.framing = framing;
        self.ranges = Ranges::No;
        self
    }

    pub fn etag(mut self, etag: Etag) -> Self {
        self.etag = etag;
        self
    }

    pub fn no_last_modified(mut self) -> Self {
        self.last_modified = None;
        self
    }

    pub fn throttle(mut self, bytes_per_second: u64) -> Self {
        self.throttle = bytes_per_second;
        self
    }

    pub fn bandwidth(mut self, bytes_per_second: u64) -> Self {
        self.bandwidth = bytes_per_second;
        self
    }

    pub fn damage(mut self, bytes: Range<u64>) -> Self {
        self.damage = Some(bytes);
        self
    }

    /// Announces the checksum of the content. Panics for a fixed body.
    pub fn digest(self) -> Self {
        let Body::Generated(content) = self.body else { panic!("a fixed body has no checksum") };
        self.header("Digest", &format!("SHA-256={}", content.sha256_base64()))
    }

    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    pub fn drop_after(mut self, bytes: u64, times: impl Into<Times>) -> Self {
        self.drop_after = Some(Fault { after: bytes, times: times.into() });
        self
    }

    pub fn stall_after(mut self, bytes: u64, times: impl Into<Times>) -> Self {
        self.stall_after = Some(Fault { after: bytes, times: times.into() });
        self
    }

    pub fn hang_up(mut self, times: impl Into<Times>) -> Self {
        self.hang_up = Some(times.into());
        self
    }

    pub fn fail(mut self, status: u16, times: impl Into<Times>) -> Self {
        self.failure = Some(Failure { status, retry_after: None, times: times.into() });
        self
    }

    pub fn fail_with_retry_after(mut self, status: u16, seconds: u64, times: impl Into<Times>) -> Self {
        self.failure = Some(Failure { status, retry_after: Some(seconds), times: times.into() });
        self
    }

    pub fn max_connections(mut self, limit: u32, overload: Overload) -> Self {
        self.max_connections = Some(limit);
        self.overload = overload;
        self
    }

    pub fn require(mut self, header: &str, value: &str) -> Self {
        self.required.push((header.into(), value.into()));
        self
    }

    pub fn login(mut self, login: ServerLogin) -> Self {
        self.login = Some(login);
        self
    }

    pub fn expire_after(mut self, requests: impl Into<Times>, status: u16) -> Self {
        self.expiry = Some((requests.into(), status));
        self
    }

    pub fn method(mut self, method: &'static str) -> Self {
        self.method = Some(method);
        self
    }

    pub fn content_type(mut self, value: &str) -> Self {
        self.content_type = value.into();
        self
    }

    pub fn disposition(mut self, value: impl Into<Vec<u8>>) -> Self {
        self.content_disposition = Some(value.into());
        self
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn gzip(mut self) -> Self {
        self.gzip = true;
        self
    }

    pub fn hook(mut self, hook: impl Fn(&Request, &mut Self) + Send + Sync + 'static) -> Self {
        self.hook = Some(Arc::new(hook));
        self
    }

    pub fn etag_value(&self) -> Option<String> {
        let Body::Generated(content) = &self.body else {
            return match &self.etag {
                Etag::Fixed(value) => Some(value.clone()),
                _ => None,
            };
        };
        let value = format!("\"{:x}-{:x}\"", content.seed, content.size);
        match &self.etag {
            Etag::Strong => Some(value),
            Etag::Weak => Some(format!("W/{value}")),
            Etag::None => None,
            Etag::Fixed(value) => Some(value.clone()),
        }
    }

    pub fn last_modified_value(&self) -> Option<String> {
        self.last_modified.map(http_date)
    }

    pub(crate) fn admits(&self, request: &Request) -> bool {
        self.required.iter().all(|(name, value)| {
            let Some(sent) = request.header(name) else { return false };
            if name.eq_ignore_ascii_case("cookie") {
                sent.split(';').any(|pair| pair.trim() == value)
            } else {
                sent == value
            }
        })
    }
}

impl fmt::Debug for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resource")
            .field("length", &self.body.len())
            .field("ranges", &self.ranges)
            .field("framing", &self.framing)
            .field("etag", &self.etag_value())
            .finish_non_exhaustive()
    }
}
