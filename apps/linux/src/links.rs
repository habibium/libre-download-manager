//! Finds web, FTP and magnet links in text from the clipboard, a drop, the command line or the add dialog.

use adw::prelude::*;
use gtk::{gdk, gio, glib};

/// What the user wants to add.
#[derive(Debug, Clone, Default)]
pub struct Offer {
    pub links: Vec<String>,
    pub torrents: Vec<gio::File>,
    /// Whoever sent it knows that there is a video, although the address may not say so.
    pub is_for_video: bool,
}

impl Offer {
    pub fn is_empty(&self) -> bool {
        self.links.is_empty() && self.torrents.is_empty()
    }

    pub fn append(&mut self, other: Self) {
        self.links = unique(self.links.iter().chain(&other.links).map(String::as_str));
        let new =
            other.torrents.into_iter().filter(|file| !self.torrents.iter().any(|known| known.equal(file)));
        self.torrents.extend(new.collect::<Vec<_>>());
        self.is_for_video |= other.is_for_video;
    }

    /// From files and links that the system passes on.
    pub fn from_files(files: impl IntoIterator<Item = gio::File>) -> Self {
        let mut offer = Self::default();
        for file in files {
            let uri = file.uri();
            if is_link(&uri) {
                offer.links.push(uri.into());
            } else if is_torrent(&file) {
                offer.torrents.push(file);
            }
        }
        offer
    }
}

impl From<Vec<String>> for Offer {
    fn from(links: Vec<String>) -> Self {
        Self { links, ..Self::default() }
    }
}

fn is_torrent(file: &gio::File) -> bool {
    let name = file.basename().unwrap_or_default();
    file.is_native() && name.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("torrent"))
}

pub fn dropped(value: &glib::Value) -> Offer {
    if let Ok(list) = value.get::<gdk::FileList>() {
        return Offer::from_files(list.files());
    }
    let text = value.get::<String>().unwrap_or_default();
    let files = text.split_whitespace().filter(|word| word.starts_with("file://"));
    let files = Offer::from_files(files.map(gio::File::for_uri));
    Offer { links: find(&text), ..files }
}

/// `None` if the user closed the dialog.
pub async fn pick_torrents(parent: &impl IsA<gtk::Widget>) -> Option<Offer> {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Torrent files"));
    filter.add_suffix("torrent");
    filter.add_mime_type("application/x-bittorrent");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog =
        gtk::FileDialog::builder().title("Add Torrent Files").accept_label("Add").filters(&filters).build();
    let window = parent.root().and_downcast::<gtk::Window>();
    let files = dialog.open_multiple_future(window.as_ref()).await.ok()?;
    let files = files.iter::<gio::File>().filter_map(Result::ok).collect::<Vec<_>>();
    Some(Offer { torrents: files, ..Offer::default() })
}

pub fn is_link(text: &str) -> bool {
    is_magnet(text) || is_web_link(text)
}

pub fn is_magnet(text: &str) -> bool {
    let Some((scheme, query)) = text.split_once(":?") else { return false };
    let query = query.to_ascii_lowercase();
    scheme.eq_ignore_ascii_case("magnet")
        && query.split('&').any(|part| part.starts_with("xt=urn:bt") && part.len() > "xt=urn:btih:".len())
        && !text.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// The name that a magnet link gives its download.
pub fn magnet_name(link: &str) -> Option<String> {
    let (_, query) = link.split_once('?')?;
    let name = query.split('&').find_map(|part| part.strip_prefix("dn="))?.replace('+', " ");
    glib::Uri::unescape_string(&name, None).map(String::from).filter(|name| !name.trim().is_empty())
}

pub fn is_web_link(text: &str) -> bool {
    has_scheme(text, &["http", "https", "ftp", "ftps"])
}

/// Something that a browser shows.
pub fn is_page(text: &str) -> bool {
    has_scheme(text, &["http", "https"])
}

fn has_scheme(text: &str, schemes: &[&str]) -> bool {
    let Some((scheme, rest)) = text.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    schemes.iter().any(|known| scheme.eq_ignore_ascii_case(known))
        && !host.is_empty()
        && !text.contains(|c: char| c.is_whitespace() || c.is_control())
}

/// Where a link leads to, without a login that may be in it.
pub fn host(link: &str) -> Option<String> {
    let host = server(link)?;
    Some(host.trim_start_matches("www.").to_owned()).filter(|host| !host.is_empty())
}

/// The same for a login, which holds for exactly this host and port.
pub fn server(link: &str) -> Option<String> {
    let (_, rest) = link.split_once("://")?;
    let server = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    Some(server.to_owned()).filter(|server| !server.is_empty())
}

/// For the eyes only: "ftp://ada:•••@files.example.com/a".
pub fn without_password(link: &str) -> String {
    let Some((scheme, rest)) = link.split_once("://") else { return link.to_owned() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    match rest[..end].rsplit_once('@').and_then(|(login, host)| Some((login.split_once(':')?, host))) {
        Some(((name, password), host)) if !password.is_empty() => {
            format!("{scheme}://{name}:•••@{host}{}", &rest[end..])
        }
        _ => link.to_owned(),
    }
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
    fn accepts_web_links() {
        for link in [
            "https://example.com",
            "http://example.com/a.iso?x=1#f",
            "HTTPS://EXAMPLE.COM/a",
            "http://[::1]:80/",
            "ftp://example.com/a",
        ] {
            assert!(is_link(link), "{link}");
        }
        for other in [
            "",
            "example.com/a",
            "sftp://example.com/a",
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
    fn browsers_show_only_some_of_them() {
        assert!(is_page("https://example.com/a"));
        for other in ["ftp://example.com/a", "javascript://a/%0aalert(1)", "file:///etc/passwd", ""] {
            assert!(!is_page(other), "{other}");
        }
    }

    #[test]
    fn a_host_is_shown_without_what_is_private() {
        assert_eq!(host("https://www.example.com/a?b").as_deref(), Some("example.com"));
        assert_eq!(
            host("ftp://ada:secret@files.example.com:2121/a").as_deref(),
            Some("files.example.com:2121")
        );
        assert_eq!(host("magnet:?xt=urn:btih:abc"), None);
        // The engine sends a login nowhere else.
        assert_eq!(
            server("https://ada:secret@www.example.com:8443/a").as_deref(),
            Some("www.example.com:8443")
        );
    }

    #[test]
    fn passwords_are_not_shown() {
        for (link, shown) in [
            ("ftp://ada:se:c@ret@files.test:21/a@b:c", "ftp://ada:•••@files.test:21/a@b:c"),
            ("https://ada:x@a.test", "https://ada:•••@a.test"),
            ("https://ada@a.test/", "https://ada@a.test/"),
            ("https://a.test/a:b@c", "https://a.test/a:b@c"),
            ("magnet:?xt=urn:btih:abc", "magnet:?xt=urn:btih:abc"),
        ] {
            assert_eq!(without_password(link), shown);
        }
    }

    #[test]
    fn offers_come_together() {
        let file = |name: &str| gio::File::for_uri(&format!("file:///tmp/{name}.torrent"));
        let mut offer = Offer::from_files([file("a"), gio::File::for_uri("https://a.test/1")]);
        offer.append(Offer::from_files([file("a"), file("b")]));
        offer.append(vec!["https://a.test/1".to_owned(), "https://a.test/2".to_owned()].into());
        assert_eq!((offer.links.len(), offer.torrents.len()), (2, 2));
    }

    #[test]
    fn accepts_magnet_links_that_name_a_torrent() {
        let hash = "9f9165d9a281a9b8e782cd5176bbcc8256fd1871";
        assert!(is_link(&format!("magnet:?xt=urn:btih:{hash}")));
        assert!(is_link(&format!("MAGNET:?dn=a+b&xt=urn:btih:{hash}&tr=udp%3A%2F%2Ft.test")));
        for other in ["magnet:", "magnet:?dn=a", "magnet:?xt=urn:btih:", "magnet:?xt=urn:sha1:abc", "magnet"]
        {
            assert!(!is_link(other), "{other}");
        }
        let text = format!("magnet:?xt=urn:btih:{hash}\nhttps://a.test/1");
        assert_eq!(only_links(&text).unwrap().len(), 2);
    }

    #[test]
    fn magnet_links_may_have_a_name() {
        let named = |name: &str| magnet_name(&format!("magnet:?xt=urn:btih:abc&dn={name}&tr=x"));
        assert_eq!(named("na%C3%AFve+file%20%26%20more.iso").as_deref(), Some("naïve file & more.iso"));
        assert_eq!(named(""), None);
        assert_eq!(magnet_name("magnet:?xt=urn:btih:abc"), None);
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
    fn files_are_torrents_or_links() {
        let offer = Offer::from_files(
            ["file:///tmp/a.torrent", "file:///tmp/B.TORRENT", "file:///tmp/c.iso", "https://a.test/1"]
                .map(gio::File::for_uri),
        );
        assert_eq!(offer.links, ["https://a.test/1"]);
        assert_eq!(offer.torrents.len(), 2);

        let text = "file:///tmp/a%20b.torrent\r\nhttps://a.test/1\r\n";
        let offer = dropped(&text.to_value());
        assert_eq!(offer.links, ["https://a.test/1"]);
        assert_eq!(offer.torrents[0].path().unwrap().to_str(), Some("/tmp/a b.torrent"));
        assert!(dropped(&"nothing".to_value()).is_empty());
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
