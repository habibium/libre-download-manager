//! Just enough HTTP/1.1 syntax for the server.

/// One request as it came in.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    /// Exactly as sent, without the query.
    pub path: String,
    pub query: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub(crate) http10: bool,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }

    /// First and last byte as requested; `None` for suffix and multiple ranges too.
    pub fn range(&self) -> Option<(u64, Option<u64>)> {
        match parse_range(self.header("range")?)? {
            RangeSpec::From(first, last) => Some((first, last)),
            RangeSpec::Last(_) => None,
        }
    }

    pub(crate) fn wants_close(&self) -> bool {
        let connection = self.header("connection").unwrap_or_default().to_ascii_lowercase();
        connection.contains("close") || (self.http10 && !connection.contains("keep-alive"))
    }

    pub(crate) fn accepts_gzip(&self) -> bool {
        self.header("accept-encoding").unwrap_or_default().split(',').any(|entry| {
            let mut parts = entry.split(';').map(str::trim);
            let coding = parts.next().unwrap_or_default();
            let refused = parts.any(|part| matches!(part, "q=0" | "q=0.0" | "q=0.00" | "q=0.000"));
            (coding.eq_ignore_ascii_case("gzip") || coding == "*") && !refused
        })
    }

    pub(crate) fn parse(head: &str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let mut start = lines.next()?.split(' ');
        let (method, target, version) = (start.next()?, start.next()?, start.next()?);
        if start.next().is_some() || !version.starts_with("HTTP/1.") {
            return None;
        }
        // Proxies and some clients send the absolute form. Elsewhere it is part of the path.
        let absolute = target.split_once("://").filter(|_| !target.starts_with('/'));
        let target = match absolute {
            Some((_, rest)) => rest.find('/').map_or("/", |slash| &rest[slash..]),
            None => target,
        };
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path, Some(query.to_owned())),
            None => (target, None),
        };
        let headers = lines
            .filter(|line| !line.is_empty())
            .map(|line| line.split_once(':').map(|(name, value)| (name.to_owned(), value.trim().to_owned())))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            method: method.to_owned(),
            path: path.to_owned(),
            query,
            headers,
            body: Vec::new(),
            http10: version == "HTTP/1.0",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RangeSpec {
    From(u64, Option<u64>),
    Last(u64),
}

impl RangeSpec {
    /// Half-open byte range, or `None` if it lies outside of the file.
    pub fn resolve(self, size: u64) -> Option<(u64, u64)> {
        match self {
            Self::From(first, _) if first >= size => None,
            Self::From(first, last) => {
                Some((first, last.map_or(size, |last| last.saturating_add(1).min(size))))
            }
            Self::Last(0) => None,
            Self::Last(_) if size == 0 => None,
            Self::Last(count) => Some((size.saturating_sub(count), size)),
        }
    }
}

/// `None` for anything a server may ignore, including multiple ranges.
pub(crate) fn parse_range(value: &str) -> Option<RangeSpec> {
    let (first, last) = value.strip_prefix("bytes=")?.trim().split_once('-')?;
    if first.is_empty() {
        return last.parse().ok().map(RangeSpec::Last);
    }
    let first = first.parse().ok()?;
    if last.is_empty() {
        return Some(RangeSpec::From(first, None));
    }
    let last = last.parse().ok()?;
    (last >= first).then_some(RangeSpec::From(first, Some(last)))
}

pub(crate) fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        410 => "Gone",
        412 => "Precondition Failed",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Unknown",
    }
}

pub(crate) fn http_date(unix_seconds: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = unix_seconds / 86_400;
    let time = unix_seconds % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{}, {day:02} {} {year} {:02}:{:02}:{:02} GMT",
        DAYS[(days % 7) as usize],
        MONTHS[month as usize - 1],
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

/// Valid gzip data in uncompressed blocks.
pub(crate) fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    let mut blocks = data.chunks(0xffff).peekable();
    if blocks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(block) = blocks.next() {
        let length = block.len() as u16;
        out.push(u8::from(blocks.peek().is_none()));
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&(!length).to_le_bytes());
        out.extend_from_slice(block);
    }
    let crc = !data.iter().fold(!0u32, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg()))
    });
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(http_date(784_111_777), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(http_date(1_709_164_800), "Thu, 29 Feb 2024 00:00:00 GMT");
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    }

    #[test]
    fn targets() {
        let path = |target: &str| Request::parse(&format!("GET {target} HTTP/1.1")).unwrap().path;
        assert_eq!(path("/a?b"), "/a");
        assert_eq!(path("http://example.com/a"), "/a");
        assert_eq!(path("http://example.com"), "/");
        assert_eq!(path("/https://example.com/a"), "/https://example.com/a");
    }

    #[test]
    fn ranges() {
        let resolve = |value: &str| parse_range(value).map(|spec| spec.resolve(100));
        assert_eq!(resolve("bytes=0-"), Some(Some((0, 100))));
        assert_eq!(resolve("bytes=10-19"), Some(Some((10, 20))));
        assert_eq!(resolve("bytes=90-500"), Some(Some((90, 100))));
        assert_eq!(resolve("bytes=-30"), Some(Some((70, 100))));
        assert_eq!(resolve("bytes=100-"), Some(None));
        assert_eq!(resolve("bytes=5-4"), None);
        assert_eq!(resolve("bytes=0-1,5-6"), None);
        assert_eq!(resolve("lines=1-2"), None);
    }

    #[test]
    fn gzip_negotiation() {
        let accepts = |value: &str| {
            Request::parse(&format!("GET / HTTP/1.1\r\nAccept-Encoding: {value}")).unwrap().accepts_gzip()
        };
        assert!(accepts("deflate, gzip;q=0.5"));
        assert!(!accepts("identity"));
        assert!(!accepts("gzip;q=0"));
    }
}
