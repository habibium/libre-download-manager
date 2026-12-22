//! Finds web links in text from the clipboard, a drop, the command line or the add dialog.

pub fn is_link(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && !host.is_empty()
        && !text.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// Every link in `text`, without duplicates.
pub fn find(text: &str) -> Vec<String> {
    unique(text.split_whitespace().filter(|word| is_link(word)))
}

/// The links if `text` consists of nothing else, so that prose which merely
/// mentions a link is left alone.
pub fn only_links(text: &str) -> Option<Vec<String>> {
    let lines = lines(text);
    (!lines.is_empty() && lines.iter().all(|line| is_link(line))).then_some(lines)
}

/// What the user typed, one entry per line. Not checked: the engine decides
/// what it accepts and explains why not.
pub fn lines(text: &str) -> Vec<String> {
    unique(text.lines().map(str::trim).filter(|line| !line.is_empty()))
}

fn unique<'a>(items: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for item in items {
        if !seen.iter().any(|known| known == item) {
            seen.push(item.to_owned());
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_web_links() {
        for link in [
            "https://example.com",
            "http://example.com/a.iso?x=1#f",
            "HTTPS://EXAMPLE.COM/a",
            "http://[::1]:80/",
        ] {
            assert!(is_link(link), "{link}");
        }
        for other in [
            "",
            "example.com/a",
            "ftp://example.com/a",
            "https://",
            "https:///a",
            "https://a b",
            "https://?a",
            "file:///etc",
        ] {
            assert!(!is_link(other), "{other}");
        }
    }

    #[test]
    fn finds_links_in_prose_and_uri_lists() {
        assert_eq!(
            find("see https://a.test/1 and\nhttps://a.test/2 https://a.test/1"),
            ["https://a.test/1", "https://a.test/2"]
        );
        assert_eq!(find("# comment\r\nhttps://a.test/1\r\n"), ["https://a.test/1"]);
        assert!(find("nothing here").is_empty());
    }

    #[test]
    fn prose_is_not_a_list_of_links() {
        assert_eq!(only_links(" https://a.test/1 \n\nhttps://a.test/2\n").unwrap().len(), 2);
        assert_eq!(only_links("see https://a.test/1"), None);
        assert_eq!(only_links("https://a.test/1\npassword"), None);
        assert_eq!(only_links(" \n "), None);
    }

    #[test]
    fn lines_keep_what_was_typed() {
        assert_eq!(
            lines(" ftp://a.test/1\n\nhello world \nftp://a.test/1"),
            ["ftp://a.test/1", "hello world"]
        );
    }
}
