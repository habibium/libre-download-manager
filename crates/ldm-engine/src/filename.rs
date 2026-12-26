//! File names come from servers and browsers and are never trusted.

use url::Url;

/// Leaves room for " (999)" and ".part" within the usual 255 byte limit.
const MAX_BYTES: usize = 200;
const FALLBACK: &str = "download";

/// Reduces `name` to a single harmless path component, or `None` if nothing is left.
pub fn sanitize(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !is_invisible_direction_mark(*c))
        // Not allowed on Windows, exFAT and NTFS drives.
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    let name = name.trim().trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return None;
    }
    let mut name = match name.strip_prefix('.') {
        Some(rest) => format!("_{rest}"),
        None => name.to_owned(),
    };
    if is_reserved_on_windows(&name) {
        name.insert(0, '_');
    }
    if cfg!(windows) && acts_when_shown_on_windows(&name) {
        name.push_str(".download");
    }
    Some(truncate(&name))
}

/// Changes only what would do harm here. For names within a folder of their own, where a dot in front hides
/// nothing from the user that matters.
pub(crate) fn for_this_system(name: &str) -> String {
    let is_override = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let is_forbidden = |c: char| cfg!(windows) && matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\\');
    let clean = |c: char| if c.is_control() || is_override(c) || is_forbidden(c) { '_' } else { c };
    let mut name: String = name.chars().map(clean).collect();
    if cfg!(windows) {
        name.truncate(name.trim_end_matches(['.', ' ']).len());
        if name.is_empty() || is_reserved_on_windows(&name) {
            name.insert(0, '_');
        }
        if acts_when_shown_on_windows(&name) {
            name.push_str(".download");
        }
    }
    name
}

/// Direction overrides can disguise "exe.txt" endings.
fn is_invisible_direction_mark(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn is_reserved_on_windows(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let is_numbered = |device: &str| {
        let number = stem.strip_prefix(device).unwrap_or_default();
        matches!(number.as_bytes(), [b'0'..=b'9']) || matches!(number, "¹" | "²" | "³")
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$")
        || is_numbered("COM")
        || is_numbered("LPT")
        // Changes how its folder looks.
        || name.eq_ignore_ascii_case("desktop.ini")
}

/// The Explorer reads these as soon as it shows their folder, and may contact a server that
/// they name. Browsers rename them as well.
fn acts_when_shown_on_windows(name: &str) -> bool {
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension).to_ascii_lowercase();
    matches!(extension.as_str(), "library-ms" | "lnk" | "local" | "scf" | "search-ms" | "url")
        || (extension.starts_with('{') && extension.ends_with('}'))
}

fn truncate(name: &str) -> String {
    if name.len() <= MAX_BYTES {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    let mut end = MAX_BYTES - extension.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    // Without an extension, the end has to be as harmless as that of the whole name was.
    format!("{}{extension}", stem[..end].trim_end_matches(['.', ' ']))
}

/// Splits "a.tar.gz" into "a" and ".tar.gz". The extension includes its dot.
pub(crate) fn split_extension(name: &str) -> (&str, &str) {
    let Some(dot) = name.rfind('.').filter(|&dot| dot > 0 && name.len() - dot <= 16) else {
        return (name, "");
    };
    match name[..dot].strip_suffix(".tar") {
        Some(stem) if !stem.is_empty() => name.split_at(stem.len()),
        _ => name.split_at(dot),
    }
}

/// "a.iso" becomes "a (2).iso".
pub fn numbered(name: &str, number: u32) -> String {
    if number == 0 {
        return name.to_owned();
    }
    let (stem, extension) = split_extension(name);
    format!("{stem} ({number}){extension}")
}

pub(crate) fn from_url(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let last = url.path_segments()?.rfind(|segment| !segment.is_empty())?;
    sanitize(&percent_decode(last))
}

/// The best name for a response: `Content-Disposition`, then the URL.
pub(crate) fn from_response(disposition: Option<&str>, url: &str, content_type: Option<&str>) -> String {
    if let Some(name) = disposition.and_then(from_disposition).and_then(|name| sanitize(&name)) {
        return name;
    }
    let name = from_url(url).unwrap_or_else(|| FALLBACK.to_owned());
    match content_type.and_then(extension_for) {
        Some(extension) if !name.contains('.') => format!("{name}{extension}"),
        _ => name,
    }
}

pub(crate) fn provisional(suggestion: Option<&str>, url: &str) -> String {
    suggestion.and_then(sanitize).or_else(|| from_url(url)).unwrap_or_else(|| FALLBACK.to_owned())
}

fn extension_for(content_type: &str) -> Option<&'static str> {
    let essence = content_type.split(';').next()?.trim().to_ascii_lowercase();
    Some(match essence.as_str() {
        "application/gzip" | "application/x-gzip" => ".gz",
        "application/json" => ".json",
        "application/pdf" => ".pdf",
        "application/vnd.android.package-archive" => ".apk",
        "application/vnd.debian.binary-package" => ".deb",
        "application/x-7z-compressed" => ".7z",
        "application/x-iso9660-image" => ".iso",
        "application/x-xz" => ".xz",
        "application/zip" => ".zip",
        "application/zstd" => ".zst",
        "audio/mpeg" => ".mp3",
        "image/gif" => ".gif",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/webp" => ".webp",
        "text/csv" => ".csv",
        "text/html" => ".html",
        "text/plain" => ".txt",
        "video/mp4" => ".mp4",
        "video/webm" => ".webm",
        _ => return None,
    })
}

pub(crate) fn from_disposition(header: &str) -> Option<String> {
    let mut plain = None;
    for (name, value) in Parameters(header.split_once(';')?.1) {
        if name.eq_ignore_ascii_case("filename*") {
            let mut parts = value.splitn(3, '\'');
            if let (Some(charset), Some(_), Some(encoded)) = (parts.next(), parts.next(), parts.next()) {
                return Some(if charset.eq_ignore_ascii_case("iso-8859-1") {
                    percent_decode_bytes(encoded).into_iter().map(char::from).collect()
                } else {
                    percent_decode(encoded)
                });
            }
        } else if name.eq_ignore_ascii_case("filename") {
            plain = Some(percent_decode(&value));
        }
    }
    plain
}

/// Iterates over `name=value` and `name="quoted; value"` pairs.
struct Parameters<'a>(&'a str);

impl<'a> Iterator for Parameters<'a> {
    type Item = (&'a str, String);

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.0.trim_start_matches([';', ' ', '\t']);
        let (name, rest) = rest.split_once('=')?;
        let rest = rest.trim_start();
        let (value, rest) = match rest.strip_prefix('"') {
            Some(quoted) => unquote(quoted),
            None => {
                let end = rest.find(';').unwrap_or(rest.len());
                (rest[..end].trim().to_owned(), &rest[end..])
            }
        };
        self.0 = rest;
        Some((name.rsplit(';').next().unwrap_or(name).trim(), value))
    }
}

fn unquote(quoted: &str) -> (String, &str) {
    let mut value = String::new();
    let mut chars = quoted.char_indices();
    while let Some((index, c)) = chars.next() {
        match c {
            '"' => return (value, &quoted[index + 1..]),
            '\\' => match chars.next() {
                // Windows paths from old servers are not escapes.
                Some((_, next)) if next == '"' || next == '\\' => value.push(next),
                Some((_, next)) => value.extend(['\\', next]),
                None => {}
            },
            c => value.push(c),
        }
    }
    (value, "")
}

pub(crate) fn percent_decode(text: &str) -> String {
    match String::from_utf8(percent_decode_bytes(text)) {
        Ok(decoded) => decoded,
        Err(_) => text.to_owned(),
    }
}

pub(crate) fn percent_decode_bytes(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |offset: usize| bytes.get(index + offset).and_then(|&b| char::from(b).to_digit(16));
        if let (b'%', Some(high), Some(low)) = (bytes[index], hex(1), hex(2)) {
            decoded.push((high * 16 + low) as u8);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_paths_and_dangerous_characters() {
        assert_eq!(sanitize("../../etc/passwd").as_deref(), Some("passwd"));
        assert_eq!(sanitize("C:\\Windows\\evil.exe").as_deref(), Some("evil.exe"));
        assert_eq!(sanitize("..").as_deref(), None);
        assert_eq!(sanitize("a/..").as_deref(), None);
        assert_eq!(sanitize("a/").as_deref(), None);
        assert_eq!(sanitize(" \u{0}\n ").as_deref(), None);
        assert_eq!(sanitize("a\u{0}b\r\n.txt").as_deref(), Some("ab.txt"));
        assert_eq!(sanitize(".bashrc").as_deref(), Some("_bashrc"));
        assert_eq!(sanitize("what?.txt. ").as_deref(), Some("what_.txt"));
        assert_eq!(sanitize("nul.txt").as_deref(), Some("_nul.txt"));
        assert_eq!(sanitize("COM1").as_deref(), Some("_COM1"));
        assert_eq!(sanitize("lpt² .txt").as_deref(), Some("_lpt² .txt"));
        assert_eq!(sanitize("com10.txt").as_deref(), Some("com10.txt"));
        assert_eq!(sanitize("a.txt:evil.exe").as_deref(), Some("a.txt_evil.exe"));
        assert_eq!(sanitize("Desktop.ini").as_deref(), Some("_Desktop.ini"));
        assert_eq!(sanitize("photo\u{202e}gpj.exe").as_deref(), Some("photogpj.exe"));
        assert_eq!(sanitize("Überraschung 日本.pdf").as_deref(), Some("Überraschung 日本.pdf"));
    }

    #[test]
    fn long_names_keep_their_extension() {
        let name = sanitize(&format!("{}.tar.gz", "ü".repeat(300))).unwrap();
        assert!(name.len() <= MAX_BYTES, "{}", name.len());
        assert!(name.ends_with("ü.tar.gz"));
        let dots = sanitize(&format!("a{}b{}", ".".repeat(250), "c".repeat(20))).unwrap();
        assert_eq!(dots, "a");
    }

    #[test]
    fn shortcuts_do_not_act_on_their_own() {
        let expected = |name: &str| if cfg!(windows) { format!("{name}.download") } else { name.to_owned() };
        for name in ["a.lnk", "A.URL", "a.scf", "a.{20D04FE0-3AEA-1069-A2D8-08002B30309D}"] {
            assert_eq!(sanitize(name), Some(expected(name)));
        }
        assert_eq!(sanitize("url").as_deref(), Some("url"));
    }

    #[test]
    fn names_within_an_archive() {
        let expected =
            |unix: &str, windows: &str| if cfg!(windows) { windows.into() } else { unix.to_owned() };
        for (name, windows) in [
            (".gitignore", ".gitignore"),
            ("aux.c", "_aux.c"),
            ("Foo::Bar.3pm", "Foo__Bar.3pm"),
            ("a. .", "a"),
            ("a.lnk", "a.lnk.download"),
            ("desktop.ini", "_desktop.ini"),
            ("a\\b", "a_b"),
        ] {
            assert_eq!(for_this_system(name), expected(name, windows));
        }
        assert_eq!(for_this_system("a\u{202e}\nb"), "a__b");
    }

    #[test]
    fn numbering() {
        assert_eq!(numbered("a.tar.gz", 1), "a (1).tar.gz");
        assert_eq!(numbered("a", 2), "a (2)");
        assert_eq!(numbered("a.iso", 0), "a.iso");
        assert_eq!(numbered("_bashrc", 1), "_bashrc (1)");
    }

    #[test]
    fn content_disposition() {
        let name = |header: &str| from_response(Some(header), "https://example.com/get?id=1", None);
        assert_eq!(name("attachment; filename=plain.zip"), "plain.zip");
        assert_eq!(name("attachment; filename=\"a; b \\\"c\\\".zip\"; size=3"), "a; b _c_.zip");
        assert_eq!(
            name("attachment; filename=\"x.zip\"; filename*=UTF-8''na%C3%AFve%20file.zip"),
            "naïve file.zip"
        );
        assert_eq!(name("attachment; filename*=iso-8859-1''caf%E9.txt"), "café.txt");
        assert_eq!(name("attachment; filename=\"..\\..\\evil.exe\""), "evil.exe");
        assert_eq!(name("attachment; filename=\"/etc/cron.d/evil\""), "evil");
        assert_eq!(name("attachment; filename*=UTF-8''..%2F..%2Fevil.sh"), "evil.sh");
        assert_eq!(name("attachment; filename=\"%E6%97%A5.txt\""), "日.txt");
        assert_eq!(name("attachment"), "get");
        assert_eq!(name("attachment; filename=\"\""), "get");
        assert_eq!(name("inline; foo; filename=a.txt"), "a.txt");
        assert_eq!(name("attachment; filename=\"unterminated.txt"), "unterminated.txt");
    }

    #[test]
    fn names_from_urls() {
        let name = |url: &str, kind: Option<&str>| from_response(None, url, kind);
        assert_eq!(name("https://example.com/a%20b.iso?x=/y.zip", None), "a b.iso");
        assert_eq!(name("https://example.com/", None), "download");
        assert_eq!(name("https://example.com/", Some("application/pdf; q=1")), "download.pdf");
        assert_eq!(name("https://example.com/x/..%2F..%2Fevil", None), "evil");
        assert_eq!(name("https://example.com/files/", Some("application/zip")), "files.zip");
    }
}
