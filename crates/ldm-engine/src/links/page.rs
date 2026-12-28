//! Reads what a web page leads to. Takes the page as a sequence of tags, so it gets along with whatever
//! is wrong between them.

use std::borrow::Cow;
use std::collections::HashMap;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use ldm_types::{Category, Link};
use url::Url;

use super::{MAX_LENGTH, MAX_LINKS, Room, describe, read};

const MAX_LABEL: usize = 200;
/// Where a page has to say how it is written.
const HEAD: usize = 4096;

/// What a page says about itself.
#[derive(Default)]
pub(crate) struct Page {
    pub title: String,
    pub links: Vec<Link>,
}

/// `address` is where the page came from.
pub(crate) fn read_page(
    content: &[u8],
    content_type: Option<&str>,
    address: &str,
    categories: &[Category],
) -> Page {
    let (text, encoding) = decode(content, content_type);
    let mut reader = Reader::new(address, encoding);
    let mut tokens = Tokens { rest: &text };
    while let Some(token) = tokens.next() {
        if reader.links.len() >= MAX_LINKS || reader.room.is_used_up() {
            break;
        }
        match token {
            Token::Text(text) => reader.text(text),
            Token::Start(tag) if tag.name == "title" => {
                let title = tokens.until_end_of("title");
                if reader.title.is_empty() {
                    reader.title = shorten(&unescape(title));
                }
            }
            Token::Start(tag) if matches!(tag.name.as_str(), "script" | "style" | "textarea") => {
                tokens.until_end_of(&tag.name);
            }
            Token::Start(tag) => reader.start(&tag),
            Token::End(name) if name == "a" => reader.open = None,
            Token::End(_) => {}
        }
    }
    let links = reader.links.into_iter();
    let links = links.map(|(url, label)| describe(&url, shorten(&label), categories)).collect();
    Page { title: reader.title, links }
}

/// The start of a file that a browser would show as a page.
pub(crate) fn looks_like_page(start: &[u8]) -> bool {
    let start = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(start);
    let mut start = start.trim_ascii_start();
    while let Some(comment) = start.strip_prefix(b"<!--") {
        let Some(end) = comment.windows(3).position(|window| window == b"-->") else { return false };
        start = comment[end + 3..].trim_ascii_start();
    }
    ["<!doctype html", "<html", "<head", "<body", "<title", "<script"]
        .iter()
        .any(|tag| start.get(..tag.len()).is_some_and(|start| start.eq_ignore_ascii_case(tag.as_bytes())))
}

fn decode<'a>(content: &'a [u8], content_type: Option<&str>) -> (Cow<'a, str>, &'static Encoding) {
    let head = &content[..content.len().min(HEAD)];
    let named = content_type.and_then(charset).or_else(|| {
        let head = String::from_utf8_lossy(head);
        let start = head.to_ascii_lowercase().find("charset=").or_else(|| head.find("encoding="))?;
        // What is written like ASCII cannot be UTF-16.
        charset(&head[start..]).map(|encoding| encoding.output_encoding())
    });
    let encoding = named.unwrap_or(if std::str::from_utf8(content).is_ok() { UTF_8 } else { WINDOWS_1252 });
    let (text, encoding, _) = encoding.decode(content);
    (text, encoding)
}

fn charset(text: &str) -> Option<&'static Encoding> {
    let start = text.to_ascii_lowercase().find("charset=").map(|start| start + 8);
    let start = start.or_else(|| text.find("encoding=").map(|start| start + 9))?;
    let label = text[start..].trim_start_matches(['"', '\'', ' ']);
    let end = label.find(|c: char| !c.is_ascii_alphanumeric() && !"-_:.".contains(c)).unwrap_or(label.len());
    Encoding::for_label(&label.as_bytes()[..end])
}

struct Reader {
    base: Option<Url>,
    is_ftps: bool,
    has_base: bool,
    encoding: &'static Encoding,
    title: String,
    links: Vec<(String, String)>,
    /// Without what is behind `#`.
    known: HashMap<String, usize>,
    /// The link whose text is being read.
    open: Option<usize>,
    room: Room,
}

impl Reader {
    fn new(address: &str, encoding: &'static Encoding) -> Self {
        let (base, is_ftps) = read(address).map_or((None, false), |(url, is_ftps)| (Some(url), is_ftps));
        let (title, links, known) = Default::default();
        Self { base, is_ftps, has_base: false, encoding, title, links, known, open: None, room: Room::new() }
    }

    fn start(&mut self, tag: &Tag) {
        let label =
            || ["title", "alt", "aria-label"].iter().find_map(|name| tag.get(name)).unwrap_or_default();
        match tag.name.as_str() {
            "base" if !self.has_base => {
                if let Some(url) = tag.get("href").and_then(|href| self.resolve(href)) {
                    (self.base, self.has_base) = (Some(url), true);
                }
            }
            "a" | "area" => {
                self.open = None;
                let target = tag.get("href").filter(|href| !href.trim_start().starts_with('#'));
                if let Some(index) = target.and_then(|href| self.add(href, "")) {
                    if tag.name == "a" {
                        self.open = Some(index);
                    }
                    if self.links[index].1.is_empty() && tag.name == "area" {
                        self.links[index].1 = label().to_owned();
                    }
                }
            }
            "img" | "video" | "audio" | "source" | "embed" | "iframe" | "track" | "input" | "enclosure"
            | "media:content" => {
                if let Some(alt) = tag.get("alt").filter(|alt| !alt.trim().is_empty()) {
                    self.text_of_link(alt);
                }
                for name in ["src", "data-src", "data-original", "url"] {
                    if let Some(address) = tag.get(name) {
                        self.add(address, label());
                    }
                }
                for name in ["srcset", "data-srcset"] {
                    if let Some(address) = tag.get(name).and_then(largest) {
                        self.add(address, label());
                    }
                }
                if let Some(poster) = tag.get("poster") {
                    self.add(poster, "");
                }
            }
            "object" => {
                if let Some(address) = tag.get("data") {
                    self.add(address, label());
                }
            }
            "meta" => {
                let property = tag.get("property").or_else(|| tag.get("name")).unwrap_or_default();
                let is_address = matches!(
                    property,
                    "og:video"
                        | "og:video:url"
                        | "og:video:secure_url"
                        | "og:audio"
                        | "og:audio:url"
                        | "og:image"
                        | "og:image:url"
                        | "twitter:player:stream"
                );
                if let Some(address) = tag.get("content").filter(|_| is_address) {
                    self.add(address, "");
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        if self.open.is_some() {
            self.text_of_link(&unescape(text));
        }
    }

    fn text_of_link(&mut self, text: &str) {
        let Some((_, label)) = self.open.map(|index| &mut self.links[index]) else { return };
        if label.len() < MAX_LABEL * 4 {
            label.push(' ');
            label.push_str(text);
        }
    }

    /// Returns its place in the list, also if it was there before.
    fn add(&mut self, address: &str, label: &str) -> Option<usize> {
        let address = address.trim();
        // Pictures may be in the page itself, for example.
        if address.len() > MAX_LENGTH {
            return None;
        }
        let is_magnet = address.get(..8).is_some_and(|start| start.eq_ignore_ascii_case("magnet:?"));
        let url = match is_magnet {
            true => address.to_owned(),
            false if address.is_empty() => return None,
            false => {
                let url = self.resolve(address)?;
                // Such a base only stands for the other kind.
                let is_ftps = self.is_ftps && url.scheme() == "ftp" && !address.starts_with("ftp:");
                super::parse(&if is_ftps { format!("ftps{}", &url.as_str()[3..]) } else { url.into() })
                    .ok()?
            }
        };
        self.room.has_read(&url);
        let key = url.split('#').next().unwrap_or_default();
        if let Some(&index) = self.known.get(key) {
            if self.links[index].1.trim().is_empty() {
                label.clone_into(&mut self.links[index].1);
            }
            return Some(index);
        }
        if self.links.len() >= MAX_LINKS || url.len() > MAX_LENGTH || !self.room.keeps(&url) {
            return None;
        }
        self.known.insert(key.to_owned(), self.links.len());
        self.links.push((url, label.to_owned()));
        Some(self.links.len() - 1)
    }

    fn resolve(&self, address: &str) -> Option<Url> {
        if address.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("ftps:")) {
            return Url::parse(address).ok();
        }
        // Servers with old pages expect their letters in parameters as well.
        let encode = encoder(self.encoding);
        Url::options().base_url(self.base.as_ref()).encoding_override(Some(&encode)).parse(address).ok()
    }
}

fn encoder(encoding: &'static Encoding) -> impl Fn(&str) -> Cow<'_, [u8]> {
    move |text| encoding.encode(text).0
}

/// The best of a list such as `small.jpg 1x, large.jpg 2x`.
fn largest(set: &str) -> Option<&str> {
    let candidates = set.split([',', '\n']).filter_map(|candidate| {
        let mut words = candidate.split_ascii_whitespace();
        let address = words.next()?;
        let size = words.next().and_then(|size| size.trim_end_matches(['w', 'x']).parse::<f64>().ok());
        Some((address, size.unwrap_or(1.0)))
    });
    candidates.max_by(|(_, a), (_, b)| a.total_cmp(b)).map(|(address, _)| address)
}

fn shorten(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let text = words.join(" ");
    match text.char_indices().nth(MAX_LABEL) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

struct Tag {
    name: String,
    attributes: Vec<(String, String)>,
}

impl Tag {
    fn get(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

enum Token<'a> {
    Text(&'a str),
    Start(Tag),
    End(String),
}

/// What is not a tag is text. Every byte is looked at once.
struct Tokens<'a> {
    rest: &'a str,
}

impl<'a> Tokens<'a> {
    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            if self.rest.is_empty() {
                return None;
            }
            let Some(tag) = self.rest.strip_prefix('<') else {
                let end = self.rest.find('<').unwrap_or(self.rest.len());
                let text = self.take(end);
                return Some(Token::Text(text));
            };
            if let Some(comment) = tag.strip_prefix("!--") {
                self.rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            } else if tag.starts_with(['!', '?']) {
                self.rest = tag.find('>').map_or("", |end| &tag[end + 1..]);
            } else if let Some(end_tag) = tag.strip_prefix('/').filter(|tag| starts_with_letter(tag)) {
                self.rest = end_tag;
                let name = self.name();
                self.rest = self.rest.find('>').map_or("", |end| &self.rest[end + 1..]);
                return Some(Token::End(name));
            } else if starts_with_letter(tag) {
                self.rest = tag;
                let name = self.name();
                let attributes = self.attributes();
                return Some(Token::Start(Tag { name, attributes }));
            } else {
                return Some(Token::Text(self.take(1)));
            }
        }
    }

    fn take(&mut self, length: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(length);
        self.rest = rest;
        taken
    }

    fn name(&mut self) -> String {
        let end = self.rest.find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'));
        self.take(end.unwrap_or(self.rest.len())).to_ascii_lowercase()
    }

    /// Up to and with the end of the tag.
    fn attributes(&mut self) -> Vec<(String, String)> {
        let mut attributes: Vec<(String, String)> = Vec::new();
        loop {
            self.rest = self.rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
            if self.rest.is_empty() {
                return attributes;
            }
            if let Some(rest) = self.rest.strip_prefix('>') {
                self.rest = rest;
                return attributes;
            }
            // One that starts with `=` has it in its name.
            let is_end = |c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>' | '=');
            let first = self.rest.chars().next().map_or(0, char::len_utf8);
            let end = self.rest[first..].find(is_end).map_or(self.rest.len(), |end| first + end);
            let name = self.take(end).to_ascii_lowercase();
            let after = self.rest.trim_start();
            let value = match after.strip_prefix('=').map(str::trim_start) {
                Some(value) => {
                    self.rest = value;
                    self.value()
                }
                None => "",
            };
            if attributes.len() < 64 && !attributes.iter().any(|(known, _)| *known == name) {
                attributes.push((name, unescape(value).into_owned()));
            }
        }
    }

    fn value(&mut self) -> &'a str {
        let Some(quote) = self.rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
            let end = self.rest.find(|c: char| c.is_ascii_whitespace() || c == '>');
            return self.take(end.unwrap_or(self.rest.len()));
        };
        self.take(1);
        let value = self.take(self.rest.find(quote).unwrap_or(self.rest.len()));
        self.take(self.rest.len().min(1));
        value
    }

    /// The content of an element that has no tags in it.
    fn until_end_of(&mut self, name: &str) -> &'a str {
        let bytes = self.rest.as_bytes();
        let is_end = |start: &usize| {
            bytes[*start] == b'<'
                && bytes.get(start + 1) == Some(&b'/')
                && bytes
                    .get(start + 2..start + 2 + name.len())
                    .is_some_and(|found| found.eq_ignore_ascii_case(name.as_bytes()))
        };
        let end = (0..bytes.len()).find(is_end).unwrap_or(bytes.len());
        self.take(end)
    }
}

fn starts_with_letter(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic())
}

/// Resolves the references that matter in addresses and names.
fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        plain.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '#').unwrap_or(rest.len());
        let is_complete = rest[end..].starts_with(';');
        match reference(&rest[..end], is_complete) {
            Some(c) => {
                plain.push(c);
                rest = &rest[end + usize::from(is_complete)..];
            }
            None => plain.push('&'),
        }
    }
    plain.push_str(rest);
    Cow::Owned(plain)
}

fn reference(name: &str, is_complete: bool) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        return char::from_u32(code.ok()?);
    }
    // Otherwise it is the next parameter of an address, such as `&lt=5`.
    if !is_complete {
        return None;
    }
    Some(match name {
        "amp" | "AMP" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "middot" => '·',
        "bull" => '•',
        "laquo" => '«',
        "raquo" => '»',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "bdquo" => '„',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "times" => '×',
        "euro" => '€',
        "auml" => 'ä',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "Auml" => 'Ä',
        "Ouml" => 'Ö',
        "Uuml" => 'Ü',
        "szlig" => 'ß',
        "eacute" => 'é',
        "egrave" => 'è',
        "agrave" => 'à',
        "aacute" => 'á',
        "ccedil" => 'ç',
        "ntilde" => 'ñ',
        "oacute" => 'ó',
        "colon" => ':',
        "sol" => '/',
        "period" => '.',
        "num" => '#',
        "equals" => '=',
        "quest" => '?',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use ldm_types::LinkKind;

    use super::*;

    const HERE: &str = "https://a.example/dir/page.html?x=1";

    fn page(html: &str) -> Page {
        read_page(html.as_bytes(), Some("text/html; charset=utf-8"), HERE, &Category::defaults())
    }

    fn urls(html: &str) -> Vec<String> {
        page(html).links.into_iter().map(|link| link.url).collect()
    }

    #[test]
    fn links_with_their_text() {
        let page = page(
            "<!DOCTYPE html><title> The &amp;\n page </title><a href='b.zip'>A <b>big</b>&nbsp;file</a> text \
             <a href=/c><img src=c.png alt='Picture of c'></a><a href='b.zip'>again</a>",
        );
        assert_eq!(page.title, "The & page");
        let found: Vec<_> = page.links.iter().map(|link| (link.url.as_str(), link.label.as_str())).collect();
        assert_eq!(
            found,
            [
                ("https://a.example/dir/b.zip", "A big file again"),
                ("https://a.example/c", "Picture of c"),
                ("https://a.example/dir/c.png", "Picture of c"),
            ]
        );
        assert_eq!(
            (page.links[0].kind, page.links[0].category.as_deref()),
            (LinkKind::File, Some("archive"))
        );
    }

    #[test]
    fn everything_with_an_address() {
        let html = r#"<meta property="og:video" content="//v.example/og.mp4">
            <area href=1 alt=one><img src="2.png" srcset="3.png 1x, 4.png 2x"><img data-src=5.png>
            <video src=6.mp4 poster=7.jpg><source src=8.webm></video><audio src=9.mp3></audio>
            <iframe src="https://www.youtube.com/embed/x"></iframe><embed src=10.pdf><object data=11.pdf></object>"#;
        let names: Vec<String> =
            urls(html).iter().map(|url| url.rsplit('/').next().unwrap().to_owned()).collect();
        assert_eq!(
            names,
            [
                "og.mp4", "1", "2.png", "4.png", "5.png", "6.mp4", "7.jpg", "8.webm", "9.mp3", "x", "10.pdf",
                "11.pdf"
            ]
        );
    }

    #[test]
    fn addresses_are_resolved() {
        assert_eq!(
            urls("<a href='../x'></a><a href='?y=2'></a><a href='//b.example/z'></a><a href='\n /w#a '></a>"),
            [
                "https://a.example/x",
                "https://a.example/dir/page.html?y=2",
                "https://b.example/z",
                "https://a.example/w#a"
            ]
        );
        assert_eq!(
            urls("<base href='/other/'><base href='/wrong/'><a href=x>"),
            ["https://a.example/other/x"]
        );
        assert_eq!(
            urls(
                "<a href='#top'>a</a><a href='mailto:a@b'>b</a><a href='javascript:x()'>c</a><a href=''>d</a>\
                  <a href='data:text/plain,x'>e</a><a href='http://['>f</a><a>g</a>"
            ),
            [""; 0]
        );
        assert_eq!(
            urls(
                "<a href='magnet:?xt=a&amp;dn=b'></a><a href='ftp://a.example/x'></a><a href='ftps://a.example/y'>"
            ),
            ["magnet:?xt=a&dn=b", "ftp://a.example/x", "ftps://a.example/y"]
        );
        let listing = read_page(b"<a href='sub/'>", None, "ftps://a.example:990/pub/", &[]);
        assert_eq!(listing.links[0].url, "ftps://a.example:990/pub/sub/");
    }

    #[test]
    fn pages_that_are_not_well_formed() {
        assert_eq!(
            urls("<A HREF = \"a\" href=b>x<a href='c'>y"),
            ["https://a.example/dir/a", "https://a.example/dir/c"]
        );
        assert_eq!(
            urls("1 < 2 <a href=a/>b</ a> <a/href=c>"),
            ["https://a.example/dir/a/", "https://a.example/dir/c"]
        );
        assert_eq!(urls("<!-- <a href=a> --><a href=b><!-- <a href=c>"), ["https://a.example/dir/b"]);
        assert_eq!(
            urls("<script>'<a href=a>'</script><style><a href=b></STYLE><a href=c><textarea><a href=d>"),
            ["https://a.example/dir/c"]
        );
        for broken in [
            "<",
            "<a",
            "<a href",
            "<a href=",
            "<a href='",
            "<a href='x",
            "</",
            "</a",
            "<!",
            "<!--",
            "<title>",
            "&",
            "<a =x>",
        ] {
            page(broken);
        }
        let page = page("<a href=a>one<a href=b>two");
        assert_eq!((page.links[0].label.as_str(), page.links[1].label.as_str()), ("one", "two"));
    }

    #[test]
    fn old_pages() {
        let latin = b"<title>Caf\xe9</title><a href='\xe9?q=\xe9'>\xe9</a>";
        for (content, kind) in [
            (latin.to_vec(), Some("text/html; charset=ISO-8859-1")),
            (latin.to_vec(), None),
            ([b"<meta charset=\"latin1\">", &latin[..]].concat(), Some("text/html")),
            ([b"<meta http-equiv=x content='text/html; charset=windows-1252'>", &latin[..]].concat(), None),
        ] {
            let page = read_page(&content, kind, HERE, &[]);
            assert_eq!((page.title.as_str(), page.links[0].label.as_str()), ("Café", "é"));
            assert_eq!(page.links[0].url, "https://a.example/dir/%C3%A9?q=%E9");
        }
        let russian =
            read_page(b"<title>\xcf\xf0\xe8\xe2\xe5\xf2", Some("text/html;charset=windows-1251"), HERE, &[]);
        assert_eq!(russian.title, "Привет");
        let wide: Vec<u8> = "\u{feff}<title>ä".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(read_page(&wide, Some("text/html"), HERE, &[]).title, "ä");
    }

    #[test]
    fn references() {
        for (text, plain) in [
            ("a&amp;b", "a&b"),
            ("?a=1&lt=2&copy=3", "?a=1&lt=2&copy=3"),
            ("&#65;&#x42;&#x43", "ABC"),
            ("&unknown; & &", "&unknown; & &"),
            ("&#xffffffff;&#0;x", "&#xffffffff;\0x"),
        ] {
            assert_eq!(unescape(text), plain);
        }
    }

    #[test]
    fn large_pages() {
        let many: String = (0..12_000).map(|number| format!("<a href={number}>")).collect();
        assert_eq!(page(&many).links.len(), MAX_LINKS);
        let started = std::time::Instant::now();
        for unit in ["<!--", "<a href='", "<script>", "<", "</a", "&", "<a x=y ", "<a href=x>text"] {
            page(&unit.repeat(200_000));
        }
        assert!(started.elapsed().as_secs() < 20);
    }

    #[test]
    fn pages_in_place_of_files() {
        for page in ["<!DOCTYPE HTML><p>", "\u{feff}\n <html lang=de>", "<!-- x --> <!-- y --><head>"] {
            assert!(looks_like_page(page.as_bytes()), "{page}");
        }
        for other in
            ["", "PK\u{3}\u{4}", "<?xml version=\"1.0\"?><feed>", "<svg>", "text <html>", "<!-- <html>"]
        {
            assert!(!looks_like_page(other.as_bytes()), "{other}");
        }
    }
}
