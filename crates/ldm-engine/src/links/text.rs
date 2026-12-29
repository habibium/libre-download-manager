//! Finds the links in whatever somebody pastes.

use std::collections::HashSet;

use ldm_types::{Category, Link};

use super::{MAX_LENGTH, MAX_LINKS, Room, describe, parse, pattern};

const SCHEMES: [&str; 5] = ["https://", "http://", "ftps://", "ftp://", "magnet:?"];
const WITHOUT_SCHEME: &str = "www.";

const TOO_LONG: &str = "this link is too long. More than 16 kB are not possible";
const TOO_LONG_TOGETHER: &str =
    "the links of this pattern are too long for so many of them. Use a smaller range, or several patterns";

/// Each once, in the order of the text. The error is fit for the user.
pub(crate) fn find(text: &str, categories: &[Category]) -> Result<Vec<Link>, String> {
    // As in JSON.
    let unescaped;
    let text = match text.contains(r":\/\/") {
        true => {
            unescaped = text.replace(r"\/", "/");
            &unescaped
        }
        false => text,
    };
    let mut links = Vec::new();
    let mut known = HashSet::new();
    let (mut position, mut room, mut is_too_long) = (0, Room::new(), false);
    while let Some((start, end)) = next(text, position) {
        position = end;
        if end - start > MAX_LENGTH {
            is_too_long = true;
            continue;
        }
        let found = text[start..end].replace("&amp;", "&").replace("&#38;", "&");
        for address in expand(&found, MAX_LINKS - links.len(), room.kept).ok_or(TOO_LONG_TOGETHER)? {
            room.has_read(&address);
            if address.len() > MAX_LENGTH {
                is_too_long = true;
                continue;
            }
            let key = address.split('#').next().unwrap_or_default().to_owned();
            if known.insert(key) && room.keeps(&address) {
                links.push(describe(&address, String::new(), categories));
            }
        }
        if links.len() >= MAX_LINKS || room.is_used_up() {
            break;
        }
    }
    if links.is_empty() && is_too_long { Err(TOO_LONG.to_owned()) } else { Ok(links) }
}

/// `None` if the links of a pattern need more than `room`.
fn expand(found: &str, limit: usize, room: usize) -> Option<Vec<String>> {
    if starts_with(found, "magnet:?") {
        return Some(vec![found.to_owned()]);
    }
    let with_scheme =
        if starts_with(found, WITHOUT_SCHEME) { format!("https://{found}") } else { found.to_owned() };
    let addresses = pattern::expand(&with_scheme, limit, room)?;
    Some(addresses.iter().filter_map(|address| parse(address).ok()).collect())
}

/// Where the next link starts and ends.
fn next(text: &str, from: usize) -> Option<(usize, usize)> {
    let mut position = from;
    loop {
        // Every scheme has a colon, and what has none has a dot.
        let found = position + text.get(position..)?.find([':', '.'])?;
        position = found + 1;
        let schemes = SCHEMES.iter().filter_map(|scheme| {
            let start = found.checked_sub(scheme.find(':')?)?;
            (start >= from && text.is_char_boundary(start) && starts_with(&text[start..], scheme))
                .then_some((start, scheme.len()))
        });
        let bare = found.checked_sub(3).filter(|&start| {
            start >= from && text.is_char_boundary(start) && starts_with(&text[start..], WITHOUT_SCHEME)
        });
        let candidate = schemes.chain(bare.map(|start| (start, WITHOUT_SCHEME.len()))).next();
        let Some((start, prefix)) = candidate else { continue };
        let before = text[..start].chars().next_back();
        if before.is_some_and(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@' | '/') && prefix == 4
        }) {
            continue;
        }
        let end = start + length(&text[start..], before);
        if end > start + prefix {
            return Some((start, end));
        }
    }
}

/// `before` stands in front of it, and may be an opening quote.
fn length(text: &str, before: Option<char>) -> usize {
    let is_end = |c: char| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '"' | '<' | '>' | '`' | '\\' | '^' | '|')
            || matches!(c, '“' | '”' | '„' | '‘' | '’' | '«' | '»' | '‹' | '›')
            || matches!(
                c,
                '、' | '。'
                    | '，'
                    | '；'
                    | '：'
                    | '！'
                    | '？'
                    | '（'
                    | '）'
                    | '《'
                    | '》'
                    | '「'
                    | '」'
                    | '【'
                    | '】'
            )
            || c == '\'' && before == Some('\'')
    };
    let link = &text[..text.find(is_end).unwrap_or(text.len())];
    let pairs = [('(', ')'), ('[', ']'), ('{', '}')];
    let mut unopened =
        pairs.map(|(open, close)| link.matches(close).count().saturating_sub(link.matches(open).count()));
    let is_punctuation = |c: char| match pairs.iter().position(|(_, close)| *close == c) {
        Some(pair) if unopened[pair] > 0 => {
            unopened[pair] -= 1;
            true
        }
        Some(_) => false,
        None => matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' | '…'),
    };
    link.trim_end_matches(is_punctuation).len()
}

fn starts_with(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    use ldm_types::LinkKind;

    use super::*;

    fn urls(text: &str) -> Vec<String> {
        let links = find(text, &Category::defaults()).unwrap_or_default();
        links.into_iter().map(|link| link.url).collect()
    }

    #[test]
    fn one_per_line() {
        assert_eq!(
            urls(
                "https://a.example/1.zip\r\n  http://b.example/2.zip\n\nftp://c.example/3\nHTTPS://a.example/1.zip"
            ),
            ["https://a.example/1.zip", "http://b.example/2.zip", "ftp://c.example/3"]
        );
        assert!(urls("").is_empty() && urls("nothing: here. at www. all http:// ftp://").is_empty());
    }

    #[test]
    fn in_prose() {
        for (text, url) in [
            ("See https://a.example/x.", "https://a.example/x"),
            ("Is it https://a.example/x?", "https://a.example/x"),
            ("(as on https://a.example/x)", "https://a.example/x"),
            ("(https://a.example/x_(y))", "https://a.example/x_(y)"),
            ("[text](https://a.example/x)", "https://a.example/x"),
            ("<https://a.example/x>, and so on", "https://a.example/x"),
            ("„https://a.example/x“", "https://a.example/x"),
            ("'https://a.example/x', 'y'", "https://a.example/x"),
            ("**https://a.example/x**", "https://a.example/x"),
            ("Get it at www.a.example/x!", "https://www.a.example/x"),
            ("请看https://a.example/x。谢谢", "https://a.example/x"),
            ("https://a.example/it's.zip", "https://a.example/it's.zip"),
            ("https://a.example/?q=a;b,c", "https://a.example/?q=a;b,c"),
            ("https://web.example/2020/http://a.example/x", "https://web.example/2020/http://a.example/x"),
            (r#"{"url":"https:\/\/a.example\/x"}"#, "https://a.example/x"),
        ] {
            assert_eq!(urls(text), [url], "{text}");
        }
    }

    #[test]
    fn in_html() {
        let text = r#"<a href="https://a.example/?a=1&amp;b=2">https://a.example/?a=1&amp;b=2</a>
            <img src='http://b.example/c.png'><a href=ftp://d.example/e>f</a>"#;
        assert_eq!(urls(text), ["https://a.example/?a=1&b=2", "http://b.example/c.png", "ftp://d.example/e"]);
    }

    #[test]
    fn parts_of_other_words() {
        for text in ["me@www.a.example", "xhttp://", "awww.nice", "http:///", "https://"] {
            assert!(urls(text).is_empty(), "{text}: {:?}", urls(text));
        }
    }

    #[test]
    fn magnet_links_stay_as_they_are() {
        let magnet = "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&dn=A+[1-3]";
        let links = find(&format!("Load {magnet}, please"), &[]).unwrap();
        assert_eq!((links[0].url.as_str(), links[0].kind), (magnet, LinkKind::Torrent));
    }

    #[test]
    fn patterns() {
        assert_eq!(
            urls("http://a.example/[09-11].jpg http://[::1]:80/x http://a.example/10.jpg"),
            [
                "http://a.example/09.jpg",
                "http://a.example/10.jpg",
                "http://a.example/11.jpg",
                "http://[::1]/x"
            ]
        );
        assert_eq!(urls("http://a.example/[1-9999999] http://b.example/[1-9]").len(), 10_000);
        assert_eq!(urls("http://img{1,2}.a.example/x").len(), 2);
    }

    #[test]
    fn patterns_do_not_multiply_long_texts() {
        let link = |length: usize| format!("http://a.example/[1-9999]/{}", "x".repeat(length));
        assert_eq!(find(&link(10_000), &[]).unwrap_err(), TOO_LONG_TOGETHER);
        assert_eq!(find(&link(20_000), &[]).unwrap_err(), TOO_LONG);
        assert_eq!(find(&link(300), &[]).unwrap().len(), 9999);
        // One that is too long does not cost the others.
        assert_eq!(urls(&format!("{} http://b.example/x", link(20_000))), ["http://b.example/x"]);
        let many = format!("http://a.example/{{{}}}", vec!["y".repeat(1000); 15].join(","));
        assert_eq!(urls(&many).len(), 1);
        // Without a pattern, what comes after the limit is left out.
        let text: String =
            (0..3000).map(|i| format!("http://a.example/{i}/{} ", "x".repeat(10_000))).collect();
        let found = urls(&text);
        assert!((400..420).contains(&found.len()), "{}", found.len());
        // Letters may get longer in an address.
        assert_eq!(find(&format!("http://a.example/{}", "ü".repeat(6000)), &[]).unwrap_err(), TOO_LONG);
    }

    #[test]
    fn long_texts_take_no_time() {
        let started = std::time::Instant::now();
        assert!(urls(&"www.".repeat(500_000)).len() <= 1);
        assert_eq!(urls(&"http://a.example/x))))))))) ".repeat(100_000)).len(), 1);
        assert_eq!(urls(&"http://a.example/[1-9999] ".repeat(40_000)).len(), 9999);
        assert!(started.elapsed().as_secs() < 20);
    }
}
