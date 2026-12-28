//! Addresses: which ones the engine takes, when two of them are the same, what they lead to, and how
//! to find them in texts and pages. Asks nobody.

mod kind;
mod page;
mod pattern;
mod text;

use ldm_types::LinkKind;
use url::Url;

use crate::Result;
use crate::error::Error;

pub(crate) use kind::describe;
pub(crate) use page::{looks_like_page, read_page};
pub(crate) use text::find;

/// Of one text or page.
pub(crate) const MAX_LINKS: usize = 10_000;

/// Of one address. Servers take half of that at most, and magnet links with many trackers fit.
const MAX_LENGTH: usize = 16 * 1024;
/// Of all addresses together, so that the answer stays far below what fits into one message.
const MAX_KEPT: usize = 4 * 1024 * 1024;
/// The same with those that occur more than once, because reading them takes time as well.
const MAX_READ: usize = 32 * 1024 * 1024;

/// What is left for more addresses of one text or page, in bytes.
struct Room {
    kept: usize,
    read: usize,
}

impl Room {
    fn new() -> Self {
        Self { kept: MAX_KEPT, read: MAX_READ }
    }

    fn is_used_up(&self) -> bool {
        self.kept == 0 || self.read == 0
    }

    fn has_read(&mut self, address: &str) {
        self.read = self.read.saturating_sub(address.len());
    }

    /// False if it does not fit any more.
    fn keeps(&mut self, address: &str) -> bool {
        let left = self.kept.checked_sub(address.len());
        self.kept = left.unwrap_or(0);
        left.is_some()
    }
}

/// Added by advertisers; the file is the same without them.
const TRACKING: [&str; 4] = ["fbclid", "gclid", "msclkid", "igshid"];
/// Parameters that make an address work for a while only.
const SIGNATURES: [&str; 16] = [
    "x-amz-signature",
    "x-amz-security-token",
    "x-goog-signature",
    "awsaccesskeyid",
    "googleaccessid",
    "signature",
    "sig",
    "expires",
    "expire",
    "expiry",
    "exp",
    "validto",
    "hdnts",
    "hdnea",
    "token",
    "policy",
];

/// `ftps` is unknown to the URL standard, which would leave its host as it is written. So it is read as
/// `ftp`. True if it was `ftps`.
pub(crate) fn read(address: &str) -> Option<(Url, bool)> {
    let address = address.trim();
    let is_ftps = address.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("ftps:"));
    let url = match is_ftps {
        true => Url::parse(&format!("ftp{}", &address[4..])),
        false => Url::parse(address),
    };
    url.ok().map(|url| (url, is_ftps))
}

/// Takes what the engine can fetch from, and returns it in its usual form.
pub(crate) fn parse(address: &str) -> Result<String> {
    let invalid = || Error::Invalid("this is not a valid URL".into());
    let (url, is_ftps) = read(address).ok_or_else(invalid)?;
    match url.scheme() {
        "http" | "https" => Ok(url.into()),
        "ftp" if !url.has_host() || has_control_characters(&url) => Err(invalid()),
        "ftp" if is_ftps => Ok(format!("ftps{}", &url.as_str()[3..])),
        "ftp" => Ok(url.into()),
        scheme => Err(Error::Invalid(format!("only http, https and ftp URLs are supported, not {scheme}"))),
    }
}

/// What `target` may hear about the page on which its address was, as browsers do it by default
/// (`strict-origin-when-cross-origin`): all of it on the same server, and only the server otherwise.
pub(crate) fn referrer_for(page: &str, target: &str) -> Option<String> {
    let (page, (target, _)) = (plain_page(page)?, read(target)?);
    if page.origin() == target.origin() {
        return Some(page.into());
    }
    let is_kept = target.scheme() == "https" || target.scheme() == "http" && page.scheme() == "http";
    is_kept.then(|| format!("{}/", page.origin().ascii_serialization()))
}

/// The page itself, without what is only for its server.
pub(crate) fn page_address(page: &str) -> Option<String> {
    plain_page(page).map(Into::into)
}

fn plain_page(page: &str) -> Option<Url> {
    let (mut page, _) = read(page)?;
    page.set_fragment(None);
    if !matches!(page.scheme(), "http" | "https") {
        return None;
    }
    page.set_username("").ok()?;
    page.set_password(None).ok()?;
    Some(page)
}

/// The same address without its password. A name stays, so that the saved password for it can be used.
pub(crate) fn without_password(address: &str) -> String {
    let Some((mut url, is_ftps)) = read(address).filter(|(url, _)| url.password().is_some()) else {
        return address.to_owned();
    };
    // Whatever has a password can be without one.
    let _ = url.set_password(None);
    if is_ftps { format!("ftps{}", &url.as_str()[3..]) } else { url.into() }
}

/// They would end one command of FTP and begin another.
fn has_control_characters(url: &Url) -> bool {
    let parts = [url.username(), url.password().unwrap_or_default(), url.path()];
    parts.into_iter().any(|part| {
        let decoded = crate::filename::percent_decode_bytes(part);
        decoded.iter().any(|byte| matches!(byte, b'\r' | b'\n' | 0))
    })
}

/// The same for all ways to write an address that usually lead to the same file.
pub(crate) fn identity(address: &str) -> String {
    let Some((url, _)) = read(address) else { return address.trim().to_owned() };
    let Some(host) = url.host_str() else { return address.trim().to_owned() };
    let scheme = url.scheme().trim_end_matches('s');
    let user = if scheme == "ftp" && !url.username().is_empty() {
        format!("{}@", url.username())
    } else {
        String::new()
    };
    let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
    let query: Vec<String> = url
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|pair| {
            let name = pair.split('=').next().unwrap_or_default().to_ascii_lowercase();
            !pair.is_empty() && !name.starts_with("utm_") && !TRACKING.contains(&name.as_str())
        })
        .map(unescaped)
        .collect();
    let query = if query.is_empty() { String::new() } else { format!("?{}", query.join("&")) };
    format!("{scheme}://{user}{}{port}{}{query}", host.trim_end_matches('.'), unescaped(url.path()))
}

/// Without escapes that change nothing, and with the others in one form.
fn unescaped(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        plain.push_str(&rest[..start]);
        let code = rest.get(start + 1..start + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok());
        let Some(code) = code else {
            plain.push('%');
            rest = &rest[start + 1..];
            continue;
        };
        match char::from(code) {
            letter if letter.is_ascii_alphanumeric() || "-._~".contains(letter) => plain.push(letter),
            _ => plain.push_str(&format!("%{code:02X}")),
        }
        rest = &rest[start + 3..];
    }
    plain + rest
}

/// It was made for somebody, and stops working after a while.
pub(crate) fn is_signed(address: &str) -> bool {
    let Some((url, _)) = read(address) else { return false };
    url.query_pairs()
        .any(|(name, value)| !value.is_empty() && SIGNATURES.contains(&name.to_ascii_lowercase().as_str()))
}

/// The address or the name are those of a file, so a web page in its place is not what somebody wanted.
pub(crate) fn promises_file(address: &str, filename: &str) -> bool {
    describe(address, String::new(), &[]).kind != LinkKind::Page || !kind::is_page_name(filename)
}

/// Host and port as a login names them. Takes whole addresses, too.
pub(crate) fn login_host(text: &str) -> Option<String> {
    let text = text.trim();
    let has_scheme = text.contains("://");
    let (url, _) = read(&if has_scheme { text.to_owned() } else { format!("ftp://{text}") })?;
    let is_plain = has_scheme || url.path() == "/" && url.username().is_empty();
    let host = url.host_str().filter(|host| !host.is_empty() && is_plain)?;
    // Without a scheme, nothing says that 21 is the usual one.
    let port = url.port().or_else(|| if has_scheme { None } else { text.ends_with(":21").then_some(21) });
    Some(match port {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn referrers() {
        let page = "https://me:secret@a.example/album/1?token=x#top";
        for (target, expected) in [
            ("https://a.example/1.zip", Some("https://a.example/album/1?token=x")),
            ("https://you:other@a.example:443/1.zip", Some("https://a.example/album/1?token=x")),
            ("https://b.example/1.zip", Some("https://a.example/")),
            ("https://a.example:8443/1.zip", Some("https://a.example/")),
            ("http://a.example/1.zip", None),
            ("ftp://a.example/1.zip", None),
            ("ftps://a.example/1.zip", None),
            ("magnet:?xt=1", None),
            ("nonsense", None),
        ] {
            assert_eq!(referrer_for(page, target).as_deref(), expected, "{target}");
        }
        let plain = "http://a.example:8080/x";
        assert_eq!(referrer_for(plain, "http://a.example:8080/y").as_deref(), Some(plain));
        assert_eq!(referrer_for(plain, "https://b.example/").as_deref(), Some("http://a.example:8080/"));
        assert_eq!(referrer_for(plain, "http://b.example/").as_deref(), Some("http://a.example:8080/"));
        for strange in
            ["", "about:blank", "file:///home/me/x.html", "ftp://a.example/", "a.example", "data:,x"]
        {
            assert_eq!(referrer_for(strange, "http://a.example/"), None, "{strange}");
        }
        assert_eq!(page_address(page).as_deref(), Some("https://a.example/album/1?token=x"));
    }

    #[test]
    fn addresses_without_passwords() {
        for (address, expected) in [
            ("https://me:secret@a.example/x?y#z", "https://me@a.example/x?y#z"),
            ("ftps://me:secret@a.example/x", "ftps://me@a.example/x"),
            ("https://me@a.example/x", "https://me@a.example/x"),
            ("https://a.example/x", "https://a.example/x"),
            ("magnet:?xt=urn:btih:1", "magnet:?xt=urn:btih:1"),
        ] {
            assert_eq!(without_password(address), expected);
        }
    }

    #[test]
    fn only_addresses_of_files() {
        assert_eq!(parse(" HTTPS://Example.com:443/a b ").unwrap(), "https://example.com/a%20b");
        assert_eq!(parse("ftp://Example.com:21/a").unwrap(), "ftp://example.com/a");
        assert_eq!(parse("FTPS://Bücher.example").unwrap(), "ftps://xn--bcher-kva.example/");
        assert_eq!(parse("ftps://example.com:990/a").unwrap(), "ftps://example.com:990/a");
        for wrong in ["", "nonsense", "ftp://", "ftps://", "http://", "file:///etc/passwd", "sftp://a/b"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
        for injection in ["ftp://a/b%0d%0aDELE%20c", "ftp://u%0aPASS@a/b", "ftp://u:p%0d@a/b", "ftps://a/%00"]
        {
            assert!(parse(injection).is_err(), "{injection}");
        }
    }

    #[test]
    fn the_same_in_other_words() {
        let same = |a: &str, b: &str| identity(a) == identity(b);
        for (a, b) in [
            ("http://example.com/a.zip", "https://EXAMPLE.com:443/a.zip#part"),
            ("https://example.com/%7Euser/a%2fb", "https://example.com/~user/a%2Fb"),
            ("https://example.com/a?", "https://example.com/a"),
            ("https://example.com/a?id=1&utm_source=x&fbclid=y", "https://example.com/a?id=1"),
            ("ftp://example.com/a", "ftps://example.com./a"),
            ("ftp://me:one@example.com/a", "ftp://me:two@example.com/a"),
        ] {
            assert!(same(a, b), "{} {}", identity(a), identity(b));
        }
        for (a, b) in [
            ("https://example.com/a", "https://example.com/A"),
            ("https://example.com/a", "https://www.example.com/a"),
            ("https://example.com/a?id=1", "https://example.com/a?id=2"),
            ("https://example.com/a", "https://example.com:8443/a"),
            ("ftp://me@example.com/a", "ftp://example.com/a"),
            ("ftp://example.com/a", "http://example.com/a"),
            ("https://example.com/100%", "https://example.com/100"),
        ] {
            assert!(!same(a, b), "{a} {b}");
        }
    }

    #[test]
    fn links_that_expire() {
        for signed in [
            "https://b.s3.amazonaws.com/a?X-Amz-Expires=300&X-Amz-Signature=5f",
            "https://cdn.example/a?Expires=1700000000&Signature=x&Key-Pair-Id=y",
            "https://a.blob.core.windows.net/a?se=2026&sig=x",
        ] {
            assert!(is_signed(signed), "{signed}");
        }
        for plain in ["https://example.com/a", "https://example.com/a?id=5&token=", "nonsense"] {
            assert!(!is_signed(plain), "{plain}");
        }
    }

    #[test]
    fn hosts_of_logins() {
        for (text, host) in [
            ("files.example.org", Some("files.example.org")),
            (" Files.Example.org:8080 ", Some("files.example.org:8080")),
            ("example.org:21", Some("example.org:21")),
            ("https://example.org/some/file", Some("example.org")),
            ("https://example.org:8443/", Some("example.org:8443")),
            ("ftps://example.org:990/", Some("example.org:990")),
            ("[::1]:2121", Some("[::1]:2121")),
            ("", None),
            ("a b", None),
            ("me@example.org", None),
            ("example.org/path", None),
        ] {
            assert_eq!(login_host(text).as_deref(), host, "{text}");
        }
    }
}
