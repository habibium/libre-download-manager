//! Requests to the server and what its answers mean.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::timeout;

use crate::Timing;
use crate::segments::UNKNOWN_END;
use crate::transport::{Request, Response, Route, Transport, TransportError};
use crate::worker::Fault;

const MAX_RETRY_AFTER: Duration = Duration::from_secs(600);
const DEFAULT_USER_AGENT: &str = concat!("LibreDownloadManager/", env!("CARGO_PKG_VERSION"));

/// Everything needed to ask the server for the file.
pub(crate) struct Source {
    pub transport: Arc<dyn Transport>,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub timing: Timing,
}

impl Source {
    /// `range` is `start..end`; an open end asks for the rest of the file.
    pub async fn get(
        &self,
        range: Option<(u64, u64)>,
        if_range: Option<&str>,
    ) -> Result<Response, TransportError> {
        let request = Request {
            url: self.url.clone(),
            headers: self.request_headers(range, if_range),
            route: Route::default(),
        };
        timeout(self.timing.response, self.transport.get(request))
            .await
            .unwrap_or_else(|_| Err(transient("the server does not respond")))
    }

    pub fn request_headers(
        &self,
        range: Option<(u64, u64)>,
        if_range: Option<&str>,
    ) -> Vec<(String, String)> {
        let mut headers = self.headers.clone();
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
    let error = TransportError {
        message: format!("the server answered {status} {}", reason.unwrap_or_default()).trim_end().to_owned(),
        transient,
        retry_after: retry_after.filter(|_| transient),
    };
    (error, matches!(status, 403 | 429 | 503 | 509))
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
