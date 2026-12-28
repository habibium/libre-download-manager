use std::io::{self, Read};
use std::time::Instant;

use flate2::Compression;
use flate2::read::{DeflateEncoder, GzEncoder, ZlibEncoder};
use ldm_engine::Error;
use ldm_engine::types::{Cookie, LinkKind};
use ldm_testserver::{Body, Resource, TestServer};

use crate::support::*;

fn cookie(domain: &str, value: &str) -> Cookie {
    Cookie {
        domain: domain.into(),
        path: "/".into(),
        name: "session".into(),
        value: value.into(),
        ..Cookie::default()
    }
}

#[test]
fn everything_that_a_page_leads_to() {
    run(async {
        let t = Fixture::new().await;
        let html = "<title>Files</title><base href='/files/'><a href='a.zip'>Archive</a><img src='b.png' alt='B'>\
                    <a href='https://youtu.be/abc'>Video</a><a href='a.zip#x'>again</a>";
        t.server.mount("/list", Resource::redirect(302, "/moved/list"));
        t.server.mount("/moved/list", Resource::html(html));
        let page = t.engine.page_links(&t.server.url("/list"), Vec::new()).await.unwrap();
        assert_eq!(page.title, "Files");
        let found: Vec<_> = page
            .links
            .iter()
            .map(|l| (l.url.clone(), l.label.as_str(), l.kind, l.category.as_deref()))
            .collect();
        assert_eq!(
            found,
            [
                (t.server.url("/files/a.zip"), "Archive again", LinkKind::File, Some("archive")),
                (t.server.url("/files/b.png"), "B", LinkKind::File, Some("picture")),
                ("https://youtu.be/abc".into(), "Video", LinkKind::Media, None),
            ]
        );
    });
}

#[test]
fn cookies_only_after_a_refusal() {
    run(async {
        let t = Fixture::new().await;
        let elsewhere = TestServer::start().await;
        let cookies = vec![cookie("127.0.0.1", "right"), cookie("other.example", "foreign")];
        let open = t.server.mount("/open", Resource::html("<a href=x>"));
        let closed =
            t.server.mount("/closed", Resource::html("<a href=y>").require("Cookie", "session=right"));
        let foreign = elsewhere.mount("/foreign", Resource::html("<a href=z>").fail(403, u32::MAX));
        t.server.mount("/away", Resource::redirect(302, foreign.url_on("localhost")));
        for file in [&open, &closed] {
            assert_eq!(t.engine.page_links(&file.url(), cookies.clone()).await.unwrap().links.len(), 1);
        }
        assert!(open.hits().iter().all(|hit| hit.header("cookie").is_none()));
        let sent: Vec<_> = closed.hits().iter().map(|hit| hit.header("cookie").map(str::to_owned)).collect();
        assert_eq!(sent, [None, Some("session=right".to_owned())]);
        let error = t.engine.page_links(&t.server.url("/away"), cookies).await.unwrap_err();
        assert!(matches!(&error, Error::Rejected(message) if message.contains("403")), "{error:?}");
        assert!(foreign.hits().iter().all(|hit| hit.header("cookie").is_none()));
    });
}

#[test]
fn what_is_no_page() {
    run(async {
        let t = Fixture::new().await;
        let file = t.server.file("/a.zip", 5 * MB);
        let error = t.engine.page_links(&file.url(), Vec::new()).await.unwrap_err();
        assert!(error.to_string().contains("not a web page"), "{error}");
        let error = t.engine.page_links(&t.server.url("/missing"), Vec::new()).await.unwrap_err();
        assert!(error.to_string().contains("404"), "{error}");
        assert!(matches!(t.engine.page_links("nonsense", Vec::new()).await, Err(Error::Invalid(_))));
        let text = Resource::html("https://a.example/x.zip\nftp://b.example/y").content_type("text/plain");
        let page = t.engine.page_links(&t.server.mount("/list.txt", text).url(), Vec::new()).await.unwrap();
        assert_eq!(page.links.len(), 2);
    });
}

#[test]
fn a_pattern_does_not_multiply_a_long_text() {
    run(async {
        let t = Fixture::new().await;
        let list = |length: usize| {
            let text = format!("http://a.example/[1-9999]/{}", "x".repeat(length));
            t.server.mount(&format!("/{length}.txt"), Resource::html(text).content_type("text/plain"))
        };
        for (length, reason) in [(10_000, "Use a smaller range"), (20_000, "More than 16 kB")] {
            let error = t.engine.page_links(&list(length).url(), Vec::new()).await.unwrap_err();
            assert!(error.to_string().contains(reason), "{error}");
        }
        let page = t.engine.page_links(&list(300).url(), Vec::new()).await.unwrap();
        assert_eq!(page.links.len(), 9999);
    });
}

/// A page can do the same with an address that all others begin with.
#[test]
fn long_addresses_in_a_page() {
    run(async {
        let t = Fixture::new().await;
        let long = "x".repeat(15_000);
        let links: String = (0..9000).map(|number| format!("<a href='{number}.zip'></a>")).collect();
        let html = format!("<img src='data:,{long}{long}'><base href='http://a.example/{long}/'>{links}");
        let page = t.server.mount("/", Resource::html(html));
        let links = t.engine.page_links(&page.url(), Vec::new()).await.unwrap().links;
        assert!((250..300).contains(&links.len()), "{}", links.len());
    });
}

/// Nobody has asked for that, but some servers do it all the same.
#[test]
fn compressed_pages() {
    run(async {
        let t = Fixture::new().await;
        let html = b"<title>Packed</title><a href='/a.zip'>A</a>".as_slice();
        let bomb = [html, &vec![b' '; 200_000_000]].concat();
        let level = Compression::fast();
        let read = |mut reader: Box<dyn Read>| {
            let mut packed = Vec::new();
            reader.read_to_end(&mut packed).unwrap();
            packed
        };
        let whole = read(Box::new(GzEncoder::new(html, level)));
        for (encoding, content) in [
            ("gzip", whole.clone()),
            ("GZIP", whole[..whole.len() - 8].to_vec()),
            ("gzip", read(Box::new(GzEncoder::new(io::Cursor::new(bomb), level)))),
            ("deflate", read(Box::new(ZlibEncoder::new(html, level)))),
            ("deflate", read(Box::new(DeflateEncoder::new(html, level)))),
        ] {
            let mut resource = Resource::html("").header("Content-Encoding", encoding);
            resource.body = Body::Bytes(content.into());
            let page = t.engine.page_links(&t.server.mount("/", resource).url(), Vec::new()).await.unwrap();
            assert_eq!((page.title.as_str(), page.links.len()), ("Packed", 1), "{encoding}");
        }
        let odd = t.server.mount("/", Resource::html(".").header("Content-Encoding", "zstd"));
        let error = t.engine.page_links(&odd.url(), Vec::new()).await.unwrap_err();
        assert!(error.to_string().contains("compressed"), "{error}");
    });
}

/// An endless page ends somewhere.
#[test]
fn enormous_pages() {
    run(async {
        let t = Fixture::new().await;
        let mut html: String =
            (0..12_000).map(|number| format!("<a href='{number}.zip'>{number}</a>\n")).collect();
        html.push_str(&" ".repeat(40_000_000));
        let page = t.server.mount("/", Resource::html(html));
        let started = Instant::now();
        let links = t.engine.page_links(&page.url(), Vec::new()).await.unwrap().links;
        assert_eq!(links.len(), 10_000);
        assert!(started.elapsed().as_secs() < 30);
    });
}

#[test]
fn links_in_a_text() {
    run(async {
        let t = Fixture::new().await;
        let links =
            t.engine.read_links("See www.a.example/[1-3].mp4, and magnet:?xt=urn:btih:00&dn=b.").unwrap();
        let shown: Vec<_> = links.iter().map(|link| (link.url.as_str(), link.category.as_deref())).collect();
        assert_eq!(
            shown,
            [
                ("https://www.a.example/1.mp4", Some("video")),
                ("https://www.a.example/2.mp4", Some("video")),
                ("https://www.a.example/3.mp4", Some("video")),
                ("magnet:?xt=urn:btih:00&dn=b", None),
            ]
        );
        assert_eq!(links[3].kind, LinkKind::Torrent);
        let too_much = format!("http://a.example/{}/[1-9999]", "x".repeat(10_000));
        assert!(matches!(t.engine.read_links(&too_much), Err(Error::Invalid(_))));
    });
}
