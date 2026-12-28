//! Requests to the server and what its answers mean.

use std::cmp::Ordering;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::time::timeout;

use crate::Timing;
use crate::logins::Logins;
use crate::segments::UNKNOWN_END;
use crate::transport::{MESSAGE, Request, Response, Route, Transport, TransportError};
use crate::worker::Fault;

const MAX_RETRY_AFTER: Duration = Duration::from_secs(600);
const STRANGER_RESPONSE: Duration = Duration::from_secs(10);
const STRANGER_STALL: Duration = Duration::from_secs(8);
const DEFAULT_USER_AGENT: &str = concat!("LibreDownloadManager/", env!("CARGO_PKG_VERSION"));

/// Everything needed to ask a server for the file.
pub(crate) struct Source {
    transport: Arc<dyn Transport>,
    pub url: String,
    headers: Vec<(String, String)>,
    pub timing: Timing,
    /// See [`Route::public_only`].
    public_only: bool,
    logins: Option<Arc<Logins>>,
    target: Mutex<Option<Target>>,
    addresses: Mutex<Addresses>,
}

/// Where the address of the file led to, to go there directly. Such links often expire.
#[derive(Clone, PartialEq, Eq)]
struct Target {
    url: String,
    headers: Vec<(String, String)>,
}

impl Source {
    pub fn new(
        transport: Arc<dyn Transport>,
        url: String,
        headers: Vec<(String, String)>,
        timing: Timing,
    ) -> Self {
        let (target, addresses) = Default::default();
        Self { transport, url, headers, timing, public_only: false, logins: None, target, addresses }
    }

    /// For an address that did not come from the user, or not together with this download.
    pub fn of_stranger(
        transport: Arc<dyn Transport>,
        url: String,
        headers: Vec<(String, String)>,
        timing: Timing,
        public_only: bool,
    ) -> Self {
        // The download does not depend on it, so there is less reason to be patient.
        let response = timing.response.min(STRANGER_RESPONSE);
        let stall = timing.stall.min(STRANGER_STALL);
        let timing = Timing { response, stall, ..timing };
        Self { public_only, ..Self::new(transport, url, headers, timing) }
    }

    /// Uses saved names and passwords if the server asks for them.
    pub fn with_logins(self, logins: Arc<Logins>) -> Self {
        Self { logins: Some(logins), ..self }
    }

    /// Asks at the address of the file. `range` is `start..end`; an open end asks for the rest.
    pub async fn get(
        &self,
        range: Option<(u64, u64)>,
        if_range: Option<&str>,
    ) -> Result<Response, TransportError> {
        self.send(self.url.clone(), &self.headers, range, if_range).await
    }

    /// Like `get`, but without the detour over redirects that are known already. Besides the time,
    /// this keeps all parts on one server where the redirects lead to many.
    pub async fn get_part(
        &self,
        range: (u64, u64),
        if_range: Option<&str>,
    ) -> Result<Response, TransportError> {
        let target = self.target.lock().unwrap().clone();
        if let Some(target) = target {
            let answer = self.send(target.url.clone(), &target.headers, Some(range), if_range).await;
            if matches!(&answer, Ok(response) if matches!(response.status, 206 | 416 | 429 | 500..)) {
                return answer;
            }
            self.target.lock().unwrap().take_if(|known| *known == target);
            answer?;
        }
        let response = self.get(Some(range), if_range).await?;
        if response.status == 206 {
            self.remember(&response);
        }
        Ok(response)
    }

    /// Call with an answer that is the file.
    pub fn remember(&self, response: &Response) {
        // The credentials in such an address would get lost on the way.
        let is_simple = !crate::http::has_credentials(&self.url);
        let steps = response.redirects.iter().map(|redirect| redirect.url.as_str());
        let steps: Vec<&str> = steps.chain([response.url.as_str()]).collect();
        let keeps_credentials = steps.windows(2).all(|pair| crate::http::is_same_origin(pair[0], pair[1]));
        let mut headers = self.headers.clone();
        headers.retain(|(name, _)| keeps_credentials || crate::http::is_safe_header(name));
        crate::http::trim_referrer(&mut headers, &response.url);
        *self.target.lock().unwrap() =
            (is_simple && steps.len() > 1).then(|| Target { url: response.url.clone(), headers });
    }

    async fn send(
        &self,
        url: String,
        headers: &[(String, String)],
        range: Option<(u64, u64)>,
        if_range: Option<&str>,
    ) -> Result<Response, TransportError> {
        // Redirects do not lead to a login, so that nobody can send the user's name around.
        let logins = self.logins.as_ref().filter(|_| url == self.url);
        let credentials = logins.and_then(|logins| logins.for_address(&url)).map(Arc::new);
        let route = Route {
            public_only: self.public_only,
            credentials: credentials.clone(),
            ..self.addresses.lock().unwrap().route()
        };
        let request = Request { url, headers: complete(headers, range, if_range), route };
        let answer = timeout(self.timing.response, self.transport.get(request)).await;
        if let (Some(logins), Some(credentials)) = (logins, credentials) {
            logins.learn(&self.url, &credentials);
        }
        answer.unwrap_or_else(|_| Err(transient("the server does not respond")))
    }

    pub fn request_headers(
        &self,
        range: Option<(u64, u64)>,
        if_range: Option<&str>,
    ) -> Vec<(String, String)> {
        complete(&self.headers, range, if_range)
    }

    pub fn addresses(&self) -> MutexGuard<'_, Addresses> {
        self.addresses.lock().unwrap()
    }
}

fn complete(
    headers: &[(String, String)],
    range: Option<(u64, u64)>,
    if_range: Option<&str>,
) -> Vec<(String, String)> {
    let mut headers = headers.to_vec();
    let mut default = |name: &str, value: &str| {
        if !headers.iter().any(|(existing, _)| existing.eq_ignore_ascii_case(name)) {
            headers.push((name.to_owned(), value.to_owned()));
        }
    };
    default("User-Agent", DEFAULT_USER_AGENT);
    default("Accept", "*/*");
    // Ranges and lengths must refer to the file itself.
    default("Accept-Encoding", "identity");
    if let Some((start, end)) = range {
        let last = if end == UNKNOWN_END { String::new() } else { (end - 1).to_string() };
        default("Range", &format!("bytes={start}-{last}"));
    }
    if let Some(validator) = if_range {
        default("If-Range", validator);
    }
    headers
}

/// What this download knows about the addresses of a host.
#[derive(Default)]
pub(crate) struct Addresses {
    known: Vec<Address>,
}

struct Address {
    ip: IpAddr,
    /// Bytes per second of a connection, on average.
    speed: Option<f64>,
    has_same_file: bool,
    is_slow: bool,
    has_other_file: bool,
}

/// Compared with the fastest address.
const FAST: f64 = 0.5;

impl Addresses {
    fn entry(&mut self, ip: IpAddr) -> &mut Address {
        let index = self.known.iter().position(|address| address.ip == ip).unwrap_or_else(|| {
            let new =
                Address { ip, speed: None, has_same_file: false, is_slow: false, has_other_file: false };
            self.known.push(new);
            self.known.len() - 1
        });
        &mut self.known[index]
    }

    pub fn measured(&mut self, ip: IpAddr, speed: f64) {
        let address = self.entry(ip);
        address.speed = Some(address.speed.map_or(speed, |old| old * 0.8 + speed * 0.2));
    }

    pub fn is_slow(&mut self, ip: IpAddr) {
        self.entry(ip).is_slow = true;
    }

    /// It sends the file that is being downloaded.
    pub fn agrees(&mut self, ip: IpAddr) {
        let address = self.entry(ip);
        (address.has_same_file, address.has_other_file) = (true, false);
    }

    /// It sends another version of the file. False if that is news from a server which had the right
    /// one: then the file has really changed.
    pub fn is_stray(&mut self, ip: Option<IpAddr>) -> bool {
        let Some(ip) = ip else { return false };
        if self.known.iter().all(|address| address.ip == ip || !address.has_same_file) {
            return false;
        }
        let address = self.entry(ip);
        address.has_other_file = !address.has_same_file;
        address.has_other_file
    }

    fn route(&self) -> Route {
        let best = self.known.iter().filter_map(|address| address.speed).fold(0.0, f64::max);
        let is_bad = |address: &Address| {
            let is_overtaken = address.speed.is_none_or(|speed| speed < best * FAST);
            address.has_other_file || address.is_slow && is_overtaken
        };
        let mut good: Vec<&Address> = self.known.iter().filter(|address| !is_bad(address)).collect();
        // Unless some are bad, the connections are better off on all of them.
        good.retain(|address| address.speed.is_some_and(|speed| speed >= best * FAST));
        good.sort_by(|a, b| b.speed.partial_cmp(&a.speed).unwrap_or(Ordering::Equal));
        let avoid: Vec<IpAddr> =
            self.known.iter().filter(|address| is_bad(address)).map(|address| address.ip).collect();
        if avoid.is_empty() {
            good.clear();
        }
        Route { prefer: good.iter().map(|address| address.ip).collect(), avoid, ..Route::default() }
    }
}

/// `bytes start-end/total` as `(start, end + 1, total)`.
pub(crate) fn content_range(response: &Response) -> Option<(u64, u64, Option<u64>)> {
    let value = response.header("content-range")?.trim();
    let (range, total) = value.strip_prefix("bytes")?.trim_start().split_once('/')?;
    let (start, last) = range.split_once('-')?;
    let (start, last) = (start.trim().parse().ok()?, last.trim().parse::<u64>().ok()?);
    let total = total.trim().parse().ok();
    (start <= last && total.is_none_or(|total| last < total)).then_some((start, last + 1, total))
}

/// The length a 416 answer reports: `bytes */total`.
pub(crate) fn unsatisfied_total(response: &Response) -> Option<u64> {
    response.header("content-range")?.trim().strip_prefix("bytes")?.trim().strip_prefix("*/")?.parse().ok()
}

pub(crate) fn content_length(response: &Response) -> Option<u64> {
    response.header("content-length")?.trim().parse().ok()
}

/// The length of the whole file, whichever part of it this is.
pub(crate) fn total_length(response: &Response) -> Option<u64> {
    match response.status {
        206 => content_range(response).and_then(|(_, _, total)| total),
        _ => content_length(response),
    }
}

pub(crate) fn accepts_ranges(response: &Response) -> bool {
    response.header("accept-ranges").is_some_and(|value| value.trim().eq_ignore_ascii_case("bytes"))
}

/// The file length a first response announces. `Err` if it is no download at all.
pub(crate) fn announced_length(response: &Response) -> Result<Option<u64>, TransportError> {
    match response.status {
        200 | 203 | 206 => Ok(total_length(response)),
        // Some servers answer this way when an empty file is requested from byte 0.
        416 if unsatisfied_total(response) == Some(0) => Ok(Some(0)),
        _ => Err(status_error(response).0),
    }
}

/// The error, and whether fewer connections might avoid it.
pub(crate) fn status_error(response: &Response) -> (TransportError, bool) {
    let status = response.status;
    let reason = hyper::StatusCode::from_u16(status).ok().and_then(|status| status.canonical_reason());
    let transient = matches!(status, 408 | 425 | 429) || (status >= 500 && !matches!(status, 501 | 505));
    let retry_after = response
        .header("retry-after")
        .and_then(|value| value.trim().parse().ok())
        .map(|seconds| Duration::from_secs(seconds).min(MAX_RETRY_AFTER));
    let message = response.header(MESSAGE).map(str::to_owned);
    let error = TransportError {
        message: message.unwrap_or_else(|| {
            format!("the server answered {status} {}", reason.unwrap_or_default()).trim_end().to_owned()
        }),
        transient,
        retry_after: retry_after.filter(|_| transient),
    };
    (error, matches!(status, 403 | 429 | 503 | 509))
}

/// The server does not hand out the file at this address, or not any more. The last two are not in any
/// standard, but some servers have them for links that have expired.
pub(crate) fn is_refusal(response: &Response) -> bool {
    matches!(response.status, 400 | 401 | 403 | 404 | 410 | 419 | 498)
}

pub(crate) fn status_fault(response: &Response) -> Fault {
    let (error, crowded) = status_error(response);
    Fault::Net { error, crowded, progressed: false }
}

pub(crate) fn permanent(message: &str) -> TransportError {
    TransportError { message: message.to_owned(), transient: false, retry_after: None }
}

pub(crate) fn transient(message: &str) -> TransportError {
    TransportError { message: message.to_owned(), transient: true, retry_after: None }
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;

    use super::*;
    use crate::transport::{Body, BoxFuture};

    struct NoBody;

    impl Body for NoBody {
        fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
            Box::pin(async { Ok(None) })
        }
    }

    fn response(status: u16, headers: &[(&str, &str)]) -> Response {
        Response {
            status,
            url: "https://example.com/a".into(),
            headers: headers.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect(),
            body: Box::new(NoBody),
            redirects: Vec::new(),
            address: None,
        }
    }

    #[test]
    fn content_ranges() {
        let parse = |value| content_range(&response(206, &[("content-range", value)]));
        assert_eq!(parse("bytes 0-99/200"), Some((0, 100, Some(200))));
        assert_eq!(parse("bytes 5-9/*"), Some((5, 10, None)));
        assert_eq!(parse("bytes 9-5/200"), None);
        assert_eq!(parse("bytes 0-200/200"), None);
        assert_eq!(parse("bytes */200"), None);
        assert_eq!(parse("items 0-1/2"), None);
    }

    #[test]
    fn status_errors() {
        let (error, crowded) = status_error(&response(404, &[]));
        assert_eq!(error.message, "the server answered 404 Not Found");
        assert!(!error.transient && !crowded);
        let (error, crowded) = status_error(&response(503, &[("retry-after", "7")]));
        assert_eq!(error.retry_after, Some(Duration::from_secs(7)));
        assert!(error.transient && crowded);
        assert!(!status_error(&response(302, &[])).0.transient);
    }
}
