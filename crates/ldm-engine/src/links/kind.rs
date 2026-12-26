//! What is behind an address, as far as it tells.

use std::sync::LazyLock;

use ldm_types::{Category, Link, LinkKind};
use url::Url;

use super::read;
use crate::filename;

/// Sites with videos or sound that yt-dlp supports, and the shape of the addresses there that lead to
/// one of them or to a list. The host counts for all below it. In a path, `*` stands for any part of a
/// name, `#` for a number and `**` for the rest, `?name` for a parameter. Those with `!` are none.
const MEDIA_SITES: &[(&str, &[&str])] = &[
    (
        "youtube.com",
        &[
            "watch?v",
            "playlist?list",
            "shorts/*",
            "live/*",
            "embed/*",
            "clip/*",
            "v/*",
            "@*",
            "@*/videos",
            "@*/shorts",
            "@*/streams",
            "@*/playlists",
            "channel/*/**",
            "c/*/**",
            "user/*/**",
        ],
    ),
    ("youtube-nocookie.com", &["embed/*"]),
    ("youtu.be", &["*"]),
    (
        "vimeo.com",
        &[
            "#",
            "#/*",
            "video/#",
            "channels/*",
            "channels/*/#",
            "groups/*/videos/#",
            "ondemand/*/**",
            "showcase/#/**",
        ],
    ),
    ("dailymotion.com", &["video/*", "embed/video/*", "playlist/*"]),
    ("dai.ly", &["*"]),
    ("clips.twitch.tv", &["!embed", "*"]),
    (
        "twitch.tv",
        &[
            "!directory",
            "!downloads",
            "!jobs",
            "!store",
            "!turbo",
            "!settings",
            "!subscriptions",
            "videos/#",
            "*/clip/*",
            "*/videos",
            "*/v/#",
            "*",
        ],
    ),
    ("vm.tiktok.com", &["*"]),
    ("vt.tiktok.com", &["*"]),
    ("tiktok.com", &["@*", "@*/video/#", "@*/live", "t/*", "embed/*"]),
    ("douyin.com", &["video/#"]),
    ("v.douyin.com", &["*"]),
    ("instagram.com", &["p/*", "reel/*", "reels/*", "tv/*", "*/p/*", "*/reel/*", "stories/*/#"]),
    (
        "facebook.com",
        &["watch?v", "watch/live?v", "video.php?v", "*/videos/**", "reel/*", "share/v/*", "share/r/*"],
    ),
    ("fb.watch", &["*"]),
    ("x.com", &["*/status/#/**", "i/broadcasts/*", "i/spaces/*"]),
    ("twitter.com", &["*/status/#/**", "i/broadcasts/*", "i/spaces/*"]),
    ("bsky.app", &["profile/*/post/*"]),
    ("reddit.com", &["r/*/comments/**", "r/*/s/*", "user/*/comments/**", "video/*"]),
    ("v.redd.it", &["*"]),
    ("bilibili.com", &["video/*", "bangumi/play/*", "audio/*", "list/**"]),
    ("live.bilibili.com", &["#"]),
    ("space.bilibili.com", &["#/**"]),
    ("bilibili.tv", &["video/*", "*/video/*", "*/play/**"]),
    ("b23.tv", &["*"]),
    ("nicovideo.jp", &["watch/*"]),
    ("nico.ms", &["*"]),
    ("youku.com", &["v_show/*", "video?vid"]),
    ("weibo.com", &["tv/show/*"]),
    ("on.soundcloud.com", &["*"]),
    (
        "soundcloud.com",
        &[
            "!discover/**",
            "!you/**",
            "!search/**",
            "!pages/**",
            "!charts/**",
            "!terms-of-use",
            "!upload",
            "*/sets/*",
            "*/*",
        ],
    ),
    ("bandcamp.com", &["track/*", "album/*"]),
    ("mixcloud.com", &["!discover/**", "*/*"]),
    ("audiomack.com", &["*/song/*", "*/album/*", "*/playlist/*"]),
    ("podcasts.apple.com", &["*/podcast/**"]),
    ("vk.com", &["video*", "clip*"]),
    ("vkvideo.ru", &["video*", "playlist/**"]),
    ("ok.ru", &["video/#", "videoembed/#", "live/#"]),
    ("rutube.ru", &["video/*", "shorts/*", "play/embed/*"]),
    ("dzen.ru", &["video/watch/*", "shorts/*"]),
    ("rumble.com", &["v*.html", "embed/*"]),
    ("odysee.com", &["@*/*", "$/embed/**"]),
    ("bitchute.com", &["video/*", "embed/*"]),
    ("kick.com", &["video/*", "*/videos/*", "*/clips/*"]),
    ("streamable.com", &["*", "e/*"]),
    ("coub.com", &["view/*"]),
    ("9gag.com", &["gag/*"]),
    ("imgur.com", &["*.gifv"]),
    ("loom.com", &["share/*", "embed/*"]),
    ("nebula.tv", &["videos/*"]),
    ("ted.com", &["talks/*"]),
    ("aparat.com", &["v/*"]),
    ("tv.naver.com", &["v/#"]),
    ("chzzk.naver.com", &["video/#", "clips/*"]),
    ("arte.tv", &["*/videos/**"]),
    ("ardmediathek.de", &["video/**"]),
    ("zdf.de", &["play/**", "video/**"]),
    ("bbc.co.uk", &["iplayer/episode/**", "iplayer/episodes/**", "sounds/play/*", "programmes/*"]),
    ("media.ccc.de", &["v/*"]),
];

/// Made by a server for people to look at.
const PAGE_EXTENSIONS: &str =
    "html htm xhtml shtml mhtml php php3 php4 php5 phtml asp aspx jsp jspx jsf do cgi cfm action";
/// Next to those of the categories.
const FILE_EXTENSIONS: &str = "bin dat img vhd vhdx vmdk qcow2 ova ovf squashfs torrent sig asc minisig sha1 \
    sha256 sha512 md5 sum json xml yaml yml toml css js mjs wasm map db sqlite parquet srt vtt ass sub lrc ttf otf woff \
    woff2 ico eps ai indd sketch fig blend stl obj step dwg dxf gpx kml log conf ini patch diff whl gem crate tgz zst \
    zipx cbz cbr crx xpi vsix ipa aab apks msu cab esd wim dll so ipsw gguf safetensors pth onnx pcap mid midi m3u m3u8 \
    pls cue part";

static USUAL_CATEGORIES: LazyLock<Vec<Category>> = LazyLock::new(Category::defaults);

/// For a list of links.
pub(crate) fn describe(address: &str, label: String, categories: &[Category]) -> Link {
    let (kind, name) = judge(address, categories);
    let filename = name.as_deref().and_then(filename::sanitize);
    let category = filename
        .as_deref()
        .filter(|_| kind == LinkKind::File)
        .and_then(|name| categories.iter().find(|category| category.holds(name)))
        .map(|category| category.id.clone());
    Link { url: address.to_owned(), kind, filename, category, label }
}

/// The end of a name that promises a web page, or nothing in particular.
pub(crate) fn is_page_name(name: &str) -> bool {
    extension(name).is_none_or(|extension| is_one_of(&extension, PAGE_EXTENSIONS))
}

fn judge(address: &str, categories: &[Category]) -> (LinkKind, Option<String>) {
    let Some((url, _)) = read(address) else { return (LinkKind::Page, None) };
    if url.scheme() == "magnet" {
        let name = url.query_pairs().find(|(name, _)| name == "dn").map(|(_, value)| value.into_owned());
        return (LinkKind::Torrent, name);
    }
    if is_media(&url) {
        return (LinkKind::Media, None);
    }
    let segments: Vec<String> =
        url.path_segments().into_iter().flatten().map(filename::percent_decode).collect();
    let last = segments.iter().rfind(|segment| !segment.is_empty());
    if url.scheme() == "ftp" {
        return match last.filter(|_| !url.path().ends_with('/')) {
            Some(name) if name.to_ascii_lowercase().ends_with(".torrent") => {
                (LinkKind::Torrent, Some(name.clone()))
            }
            Some(name) => (LinkKind::File, Some(name.clone())),
            None => (LinkKind::Page, None),
        };
    }
    let is_file = |name: &str| {
        extension(name).is_some_and(|extension| {
            is_one_of(&extension, FILE_EXTENSIONS)
                || categories
                    .iter()
                    .chain(&*USUAL_CATEGORIES)
                    .any(|category| category.extensions.contains(&extension))
        })
    };
    // Some scripts tell the name of what they send, as do links into the storage of Amazon.
    let named = url.query_pairs().find_map(|(name, value)| {
        let name = name.to_ascii_lowercase();
        let value = match name.as_str() {
            "response-content-disposition" | "rscd" => filename::from_disposition(&value)?,
            "file" | "filename" | "file_name" | "name" | "download" => value.into_owned(),
            _ => return None,
        };
        let name = value.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        is_file(&name).then_some(name)
    });
    // As at SourceForge: `…/program.zip/download`.
    let before = segments.iter().rev().filter(|segment| !segment.is_empty()).nth(1);
    let candidates = [
        last.filter(|_| !url.path().ends_with('/')),
        before.filter(|_| last.is_some_and(|last| last == "download")),
    ];
    let name = candidates.into_iter().flatten().find(|name| is_file(name)).cloned().or(named);
    match name.filter(|_| !shows_files(&url, &segments)) {
        Some(name) if name.to_ascii_lowercase().ends_with(".torrent") => (LinkKind::Torrent, Some(name)),
        Some(name) => (LinkKind::File, Some(name)),
        None => (LinkKind::Page, None),
    }
}

/// Pages about something that is called like a file.
fn shows_files(url: &Url, segments: &[String]) -> bool {
    let host = url.host_str().unwrap_or_default();
    let second = segments.get(2).map(String::as_str).unwrap_or_default();
    match host {
        "github.com" => matches!(second, "blob" | "tree" | "issues" | "pull" | "commits" | "blame"),
        _ => {
            segments.first().is_some_and(|first| first == "wiki")
                || segments.windows(2).any(|two| two == ["-", "blob"])
        }
    }
}

fn is_media(url: &Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(host);
    let is_below =
        |site: &str| host.strip_suffix(site).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    let Some((_, shapes)) =
        MEDIA_SITES.iter().filter(|(site, _)| is_below(site)).max_by_key(|(site, _)| site.len())
    else {
        return false;
    };
    let path: Vec<&str> = url.path_segments().into_iter().flatten().filter(|part| !part.is_empty()).collect();
    for shape in *shapes {
        let (shape, is_wanted) = shape.strip_prefix('!').map_or((*shape, true), |shape| (shape, false));
        let (shape, parameter) =
            shape.split_once('?').map_or((shape, None), |(shape, name)| (shape, Some(name)));
        let has_parameter = parameter
            .is_none_or(|wanted| url.query_pairs().any(|(name, value)| name == wanted && !value.is_empty()));
        if has_parameter && matches(shape, &path) {
            return is_wanted;
        }
    }
    false
}

fn matches(shape: &str, path: &[&str]) -> bool {
    let mut path = path.iter();
    for wanted in shape.split('/') {
        if wanted == "**" {
            return true;
        }
        let Some(part) = path.next() else { return false };
        let is_right = match wanted.split_once('*') {
            Some((start, end)) => {
                part.len() > start.len() + end.len() && part.starts_with(start) && part.ends_with(end)
            }
            None if wanted == "#" => part.bytes().all(|byte| byte.is_ascii_digit()),
            None => *part == wanted,
        };
        if !is_right {
            return false;
        }
    }
    path.next().is_none()
}

fn extension(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| extension.to_ascii_lowercase())
}

fn is_one_of(extension: &str, list: &str) -> bool {
    list.split_ascii_whitespace().any(|one| one == extension)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(address: &str) -> LinkKind {
        describe(address, String::new(), &Category::defaults()).kind
    }

    #[test]
    fn videos() {
        for address in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=5",
            "https://m.youtube.com/watch?list=x&v=y",
            "https://youtube.com/shorts/abc",
            "https://www.youtube.com/playlist?list=PL1",
            "https://www.youtube.com/@name",
            "https://music.youtube.com/watch?v=a",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://vimeo.com/76979871",
            "https://player.vimeo.com/video/76979871",
            "https://www.dailymotion.com/video/x8abc",
            "https://www.twitch.tv/videos/123",
            "https://www.twitch.tv/somebody",
            "https://clips.twitch.tv/Name-x",
            "https://www.tiktok.com/@name/video/123",
            "https://vm.tiktok.com/ZM1/",
            "https://www.instagram.com/reel/Cx1/",
            "https://www.facebook.com/watch/?v=1",
            "https://www.facebook.com/somebody/videos/title/123/",
            "https://fb.watch/x/",
            "https://x.com/name/status/123",
            "https://twitter.com/name/status/123/video/1",
            "https://www.reddit.com/r/videos/comments/1abc/title/",
            "https://old.reddit.com/r/videos/comments/1abc/title/",
            "https://www.bilibili.com/video/BV1x/",
            "https://soundcloud.com/artist/track",
            "https://soundcloud.com/artist/sets/album",
            "https://artist.bandcamp.com/track/song",
            "https://rumble.com/v1abc-title.html",
        ] {
            assert_eq!(kind(address), LinkKind::Media, "{address}");
        }
    }

    #[test]
    fn other_pages_of_the_same_sites() {
        for address in [
            "https://www.youtube.com/",
            "https://www.youtube.com/watch",
            "https://www.youtube.com/feed/subscriptions",
            "https://support.google.com/youtube",
            "https://notyoutube.com/watch?v=1",
            "https://youtube.com.example/watch?v=1",
            "https://vimeo.com/features",
            "https://www.twitch.tv/directory",
            "https://www.instagram.com/somebody/",
            "https://x.com/name",
            "https://www.reddit.com/r/videos/",
            "https://soundcloud.com/discover/sets",
            "https://soundcloud.com/artist",
        ] {
            assert_eq!(kind(address), LinkKind::Page, "{address}");
        }
    }

    #[test]
    fn files_and_pages() {
        for (address, name) in [
            ("https://example.com/a/b%20c.ISO?x=1#y", "b c.ISO"),
            ("https://example.com/get.php?file=a.zip", "a.zip"),
            (
                "https://b.s3.amazonaws.com/x?response-content-disposition=attachment%3B%20filename%3Da.pdf",
                "a.pdf",
            ),
            ("https://sourceforge.net/projects/x/files/x-1.0.zip/download", "x-1.0.zip"),
            ("https://github.com/o/r/releases/download/v1/a.tar.gz", "a.tar.gz"),
            ("ftp://example.com/pub/README", "README"),
            ("ftps://example.com/pub/a.zip", "a.zip"),
        ] {
            let link = describe(address, String::new(), &[]);
            assert_eq!((link.kind, link.filename.as_deref()), (LinkKind::File, Some(name)), "{address}");
        }
        for address in [
            "https://example.com",
            "https://example.com/a/",
            "https://example.com/a.html",
            "https://example.com/a.php?id=1",
            "https://example.com/release/v1.2",
            "https://example.com/some.name",
            "https://en.wikipedia.org/wiki/Node.js",
            "https://github.com/o/r/blob/main/a.zip",
            "ftp://example.com/pub/",
        ] {
            assert_eq!(kind(address), LinkKind::Page, "{address}");
        }
        assert_eq!(kind("https://example.com/a.torrent"), LinkKind::Torrent);
        assert_eq!(kind("ftp://example.com/a.torrent"), LinkKind::Torrent);
        let magnet = describe("magnet:?xt=urn:btih:00&dn=A%2FB+c", String::new(), &[]);
        assert_eq!((magnet.kind, magnet.filename.as_deref()), (LinkKind::Torrent, Some("B c")));
    }

    #[test]
    fn categories_come_from_the_settings() {
        let own = Category { id: "raw".into(), extensions: vec!["cr3x".into()], ..Category::default() };
        let link = describe("https://example.com/a.cr3x", String::new(), std::slice::from_ref(&own));
        assert_eq!((link.kind, link.category.as_deref()), (LinkKind::File, Some("raw")));
        let link = describe("https://example.com/a.mp4", String::new(), &Category::defaults());
        assert_eq!(link.category.as_deref(), Some("video"));
    }

    #[test]
    fn names_of_pages() {
        for name in ["a.html", "a.PHP", "download", "", ".x"] {
            assert!(is_page_name(name), "{name}");
        }
        assert!(!is_page_name("a.zip") && !is_page_name("a.unknown"));
    }
}
