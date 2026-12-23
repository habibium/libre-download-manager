//! Documents that list the checksums and mirrors of a file: Metalink 4 (RFC 5854) and its
//! predecessor, as far as both use the same names.

use std::borrow::Cow;

use crate::checksum::{Algorithm, Checksum};

/// Real ones have four levels.
const MAX_DEPTH: usize = 32;
/// Such as `#x10FFFF;`.
const MAX_ENTITY: usize = 10;

pub(crate) struct Metalink {
    pub checksum: Option<Checksum>,
    /// The best one first.
    pub urls: Vec<String>,
}

#[derive(Default)]
struct File {
    name: String,
    size: Option<u64>,
    checksum: Option<Checksum>,
    urls: Vec<(u32, String)>,
}

/// What the document says about the file with this name and size. `None` if that is nothing or about
/// another version.
pub(crate) fn parse(document: &str, name: &str, size: u64) -> Option<Metalink> {
    let mut files = files(document)?;
    let index = match files.len() {
        1 => 0,
        _ => files.iter().position(|file| file.name.rsplit('/').next() == Some(name))?,
    };
    let mut file = files.swap_remove(index);
    if file.size.is_some_and(|other| other != size) {
        return None;
    }
    file.urls.sort_by_key(|(priority, _)| *priority);
    Some(Metalink { checksum: file.checksum, urls: file.urls.into_iter().map(|(_, url)| url).collect() })
}

fn files(document: &str) -> Option<Vec<File>> {
    let mut files: Vec<File> = Vec::new();
    // Of the open elements, with the attributes of the innermost one.
    let mut path: Vec<&str> = Vec::new();
    let mut attributes = "";
    let mut text = String::new();
    let mut tokens = Tokens { rest: document, is_empty: false };
    while let Some(token) = tokens.next()? {
        match token {
            Token::Open(name, own_attributes) => {
                if path.len() == MAX_DEPTH {
                    return None;
                }
                path.push(name);
                attributes = own_attributes;
                text.clear();
                if name == "file" {
                    files.push(File {
                        name: attribute(attributes, "name").unwrap_or_default(),
                        ..File::default()
                    });
                }
            }
            Token::Text(piece) => text.push_str(&piece),
            Token::Close => {
                let element = path.pop()?;
                // Hashes inside of `pieces` are those of parts.
                let is_about_file = path.iter().rev().find(|name| matches!(**name, "file" | "pieces"));
                if let Some(file) = files.last_mut().filter(|_| is_about_file == Some(&"file")) {
                    file.add(element, attributes, text.trim());
                }
                text.clear();
            }
        }
    }
    path.is_empty().then_some(files)
}

impl File {
    fn add(&mut self, element: &str, attributes: &str, text: &str) {
        match element {
            "size" => self.size = text.parse().ok(),
            "hash" => {
                let algorithm = attribute(attributes, "type").and_then(|name| Algorithm::parse(&name));
                let checksum = algorithm.and_then(|algorithm| Checksum::new(algorithm, text));
                if let Some(checksum) = checksum
                    && self.checksum.as_ref().is_none_or(|known| known.algorithm < checksum.algorithm)
                {
                    self.checksum = Some(checksum);
                }
            }
            "url" => {
                let number = |name| attribute(attributes, name).and_then(|value| value.parse::<u32>().ok());
                // The predecessor counts from 100 down.
                let priority =
                    number("priority").or(number("preference").map(|value| 100u32.saturating_sub(value)));
                self.urls.push((priority.unwrap_or(u32::MAX), text.to_owned()));
            }
            _ => {}
        }
    }
}

enum Token<'a> {
    /// The name without prefix, and the text of the attributes.
    Open(&'a str, &'a str),
    Text(Cow<'a, str>),
    Close,
}

/// Just enough XML.
struct Tokens<'a> {
    rest: &'a str,
    /// The element that was just opened has no content and is closed next.
    is_empty: bool,
}

impl<'a> Tokens<'a> {
    /// `None` for a document that is damaged or tries to define entities, `Some(None)` at the end.
    fn next(&mut self) -> Option<Option<Token<'a>>> {
        if std::mem::take(&mut self.is_empty) {
            return Some(Some(Token::Close));
        }
        loop {
            let text = self.rest;
            if text.is_empty() {
                return Some(None);
            }
            let Some(tag) = text.strip_prefix('<') else {
                let end = text.find('<').unwrap_or(text.len());
                self.rest = &text[end..];
                return Some(Some(Token::Text(unescape(&text[..end]))));
            };
            if let Some(comment) = tag.strip_prefix("!--") {
                self.rest = comment.split_once("-->")?.1;
            } else if let Some(instruction) = tag.strip_prefix('?') {
                self.rest = instruction.split_once("?>")?.1;
            } else if let Some(data) = tag.strip_prefix("![CDATA[") {
                let (data, rest) = data.split_once("]]>")?;
                self.rest = rest;
                return Some(Some(Token::Text(data.into())));
            } else if tag.starts_with('!') {
                return None;
            } else {
                return self.tag(tag).map(Some);
            }
        }
    }

    fn tag(&mut self, tag: &'a str) -> Option<Token<'a>> {
        let mut quote = None;
        let end = tag.find(|c| {
            match quote {
                Some(open) if c == open => quote = None,
                None if matches!(c, '"' | '\'') => quote = Some(c),
                _ => {}
            }
            c == '>' && quote.is_none()
        })?;
        self.rest = &tag[end + 1..];
        let content = &tag[..end];
        if content.starts_with('/') {
            return Some(Token::Close);
        }
        self.is_empty = content.ends_with('/');
        let content = content.trim_end_matches('/');
        let (name, attributes) = content.split_once(char::is_whitespace).unwrap_or((content, ""));
        Some(Token::Open(name.rsplit(':').next().unwrap_or(name), attributes))
    }
}

fn attribute(attributes: &str, wanted: &str) -> Option<String> {
    let mut rest = attributes;
    loop {
        let (name, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, after) = after[1..].split_once(quote)?;
        if name.trim() == wanted {
            return Some(unescape(value).into_owned());
        }
        rest = after;
    }
}

fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return text.into();
    }
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        plain.push_str(before);
        // Only so far, or many of these signs would each search the whole document.
        let end = after.bytes().take(MAX_ENTITY).position(|byte| byte == b';');
        let entity = end.and_then(|end| Some((character(&after[..end])?, &after[end + 1..])));
        match entity {
            Some((c, after)) => {
                plain.push(c);
                rest = after;
            }
            None => {
                plain.push('&');
                rest = after;
            }
        }
    }
    plain.push_str(rest);
    plain.into()
}

fn character(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix('x') {
                Some(digits) => u32::from_str_radix(digits, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "b25a7d4a5a9d119c60a8aecee7eaa2ee843e2012a834f19dba251e111bc5ddf4";

    /// Shortened from what download.opensuse.org sends.
    fn document() -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<metalink xmlns="urn:ietf:params:xml:ns:metalink">
  <generator>MirrorCache</generator>
  <origin dynamic="true">https://download.opensuse.org/a.iso</origin>
  <publisher><name>openSUSE</name><url>download.opensuse.org</url></publisher>
  <file name="a.iso">
    <size>423624704</size>
    <!-- <mtime>1797895860</mtime> -->
    <hash type="md5">1d866cc98bbc5e1137609d4d906dc538</hash>
    <hash type="sha-256">{HASH}</hash>
    <hash type="sha-1">e70b48e3df948425d2ea7cbcf4a202fcaefe5dbc</hash>
    <pieces length="4194304" type="sha-512"><hash>d638</hash></pieces>
    <url location="EE" priority="3">https://c.example/a.iso</url>
    <!-- Mirrors in other parts of the world:  -->
    <url location='ZA' priority='1'>
      https://a.example/a.iso?x=1&amp;y=2
    </url>
    <url location="FI" priority="2"><![CDATA[https://b.example/a&b.iso]]></url>
    <empty/>
  </file>
</metalink>"#
        )
    }

    #[test]
    fn hashes_and_mirrors_of_the_file() {
        let metalink = parse(&document(), "anything", 423_624_704).unwrap();
        assert_eq!(metalink.checksum.unwrap().to_string(), format!("sha256:{HASH}"));
        assert_eq!(
            metalink.urls,
            ["https://a.example/a.iso?x=1&y=2", "https://b.example/a&b.iso", "https://c.example/a.iso"]
        );
        assert!(parse(&document(), "a.iso", 423_624_705).is_none(), "another version");
    }

    #[test]
    fn one_of_several_files() {
        let document = "<m:metalink xmlns:m='x'><m:file name='x/a'><m:url>https://a/</m:url></m:file>\
                        <m:file name='b'><m:size>5</m:size></m:file></m:metalink>";
        assert_eq!(parse(document, "a", 5).unwrap().urls, ["https://a/"]);
        assert!(parse(document, "b", 5).unwrap().urls.is_empty());
        assert!(parse(document, "b", 6).is_none());
        assert!(parse(document, "c", 5).is_none());
    }

    #[test]
    fn the_older_version() {
        let document = format!(
            "<metalink version='3.0'><files><file name='a'><size>5</size><verification>\
             <hash type='sha256'>{HASH}</hash><pieces type='sha1'><hash piece='0'>00</hash></pieces></verification>\
             <resources><url type='http' preference='90'>http://b/</url><url preference='99'>http://a/</url>\
             </resources></file></files></metalink>"
        );
        let metalink = parse(&document, "a", 5).unwrap();
        assert_eq!(metalink.urls, ["http://a/", "http://b/"]);
        assert!(metalink.checksum.is_some());
    }

    #[test]
    fn damaged_documents() {
        let whole = document();
        for end in (0..whole.len()).filter(|&end| whole.is_char_boundary(end)) {
            assert!(parse(&whole[..end], "a.iso", 423_624_704).is_none(), "cut off at {end}");
        }
        for document in [
            "<!DOCTYPE x [<!ENTITY a 'b'>]><metalink><file name='a'/></metalink>",
            "<file name='a'></file></file>",
            "<html><body>Not found</body></html>",
            "<file name='a",
            "&&&;<>",
            "</>",
        ] {
            assert!(parse(document, "a", 1).is_none(), "{document}");
        }
        assert_eq!(unescape("&amp;&#65;&#x42;&nbsp;&&lt;"), "&AB&nbsp;&<");
        assert_eq!(attribute("a = \"1>\" b='2'", "b").as_deref(), Some("2"));
        assert_eq!(attribute("a b", "b"), None);
    }

    /// A megabyte of each took minutes when every sign searched the rest of the document.
    #[test]
    fn hostile_documents_are_cheap() {
        let started = std::time::Instant::now();
        let ampersands =
            format!("<metalink><file name=\"a\"><url>{}</url></file></metalink>", "&".repeat(1 << 20));
        assert!(parse(&ampersands, "a", 1).is_some());
        assert!(parse(&"<a>".repeat(1 << 18), "a", 1).is_none());
        assert!(started.elapsed().as_secs() < 2, "{:?}", started.elapsed());
        assert_eq!(unescape("&#x10FFFF;&amp;&toolongtobetrue;&"), "\u{10ffff}&&toolongtobetrue;&");
    }
}
