//! Recognises a published checksum in whatever form it was copied.

use gtk::glib;

const KINDS: [(&str, &str, usize); 4] =
    [("md5", "MD5", 32), ("sha1", "SHA-1", 40), ("sha256", "SHA-256", 64), ("sha512", "SHA-512", 128)];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checksum {
    /// "SHA-256"
    pub kind: &'static str,
    /// As the engine wants it, such as `sha256:9f86d0…`.
    pub value: String,
}

/// `Ok(None)` if there is nothing yet. An error says what is wrong.
pub fn read(text: &str) -> Result<Option<Checksum>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let named = named_kind(text);
    // The longest, because file names next to a checksum may look like short ones.
    let digits = text.split(|c: char| !c.is_ascii_hexdigit()).max_by_key(|part| part.len()).unwrap_or("");
    if let Some(&(prefix, kind, _)) = KINDS.iter().find(|(.., length)| *length == digits.len()) {
        return match named {
            Some(other) if other != prefix => Err(format!("This is as long as {kind}")),
            _ => Ok(Some(Checksum { kind, value: format!("{prefix}:{}", digits.to_ascii_lowercase()) })),
        };
    }
    if let Some(checksum) = named.and_then(|prefix| from_base64(text, prefix)) {
        return Ok(Some(checksum));
    }
    let closest = KINDS.iter().find(|(prefix, ..)| Some(*prefix) == named);
    let closest = closest.or_else(|| KINDS.iter().find(|(.., length)| *length > digits.len()));
    match (digits.len(), closest) {
        (96, None) | (96, Some((_, "SHA-512", _))) => Err("SHA-384 cannot be checked".into()),
        (found, Some((_, kind, length))) if found >= 8 && digits.len() * 2 > text.len() => {
            Err(format!("{found} of the {length} characters of {kind}"))
        }
        _ => Err("Not a checksum".into()),
    }
}

/// "sha256:…", "SHA-256 (file.iso) = …", "sha256-…"
fn named_kind(text: &str) -> Option<&'static str> {
    let start: String =
        text.to_ascii_lowercase().chars().filter(|c| !matches!(c, '-' | '_' | ' ')).take(6).collect();
    let names = KINDS.iter().map(|(prefix, ..)| *prefix);
    names.filter(|prefix| start.starts_with(prefix)).max_by_key(|prefix| prefix.len())
}

/// As on websites that use subresource integrity.
fn from_base64(text: &str, prefix: &'static str) -> Option<Checksum> {
    let (_, encoded) = text.split_once(['-', ':', '='])?;
    let bytes = glib::base64_decode(encoded.trim());
    let (_, kind, _) = KINDS.iter().find(|(name, _, length)| *name == prefix && length / 2 == bytes.len())?;
    let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(Checksum { kind, value: format!("{prefix}:{digits}") })
}

/// Splits what the engine reports into kind and digits.
pub fn display(value: &str) -> (&str, &str) {
    let Some((prefix, digits)) = value.split_once(':') else { return ("Checksum", value) };
    let kind = KINDS.iter().find(|(name, ..)| *name == prefix).map_or(prefix, |(_, kind, _)| *kind);
    (kind, digits)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA256: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn value(text: &str) -> Option<String> {
        read(text).unwrap().map(|checksum| checksum.value)
    }

    #[test]
    fn the_length_tells_the_kind() {
        for (length, kind) in [(32, "MD5"), (40, "SHA-1"), (64, "SHA-256"), (128, "SHA-512")] {
            assert_eq!(read(&"aB".repeat(length / 2)).unwrap().unwrap().kind, kind);
        }
        assert_eq!(value(&SHA256.to_uppercase()), Some(format!("sha256:{SHA256}")));
        assert_eq!(value(" \n"), None);
    }

    #[test]
    fn usual_ways_to_publish_one_are_understood() {
        for text in [
            format!("sha256:{SHA256}"),
            format!("SHA-256: {SHA256}"),
            format!("{SHA256}  debian-13.iso"),
            format!("{SHA256} *deadbeef.iso\n"),
            format!("SHA256 (debian-13.iso) = {SHA256}"),
            "sha256-n4bQgYhMfWWaL+qgxVrQFaO/TxsrC4Is0V1sFbDwCgg=".into(),
        ] {
            assert_eq!(value(&text), Some(format!("sha256:{SHA256}")), "{text}");
        }
    }

    #[test]
    fn what_is_wrong_is_explained() {
        let error = |text: &str| read(text).unwrap_err();
        assert_eq!(error(&SHA256[1..]), "63 of the 64 characters of SHA-256");
        assert_eq!(error(&format!("md5:{SHA256}")), "This is as long as SHA-256");
        assert_eq!(error("sha256:"), "Not a checksum");
        assert_eq!(error("sha512:9f86d0818"), "9 of the 128 characters of SHA-512");
        assert_eq!(error("see the website"), "Not a checksum");
        assert_eq!(error(&"a".repeat(96)), "SHA-384 cannot be checked");
        assert_eq!(error(&"a".repeat(200)), "Not a checksum");
    }

    #[test]
    fn kinds_have_a_name_people_know() {
        assert_eq!(display("sha256:abc"), ("SHA-256", "abc"));
        assert_eq!(display("blake3:abc"), ("blake3", "abc"));
        assert_eq!(display("abc"), ("Checksum", "abc"));
    }
}
