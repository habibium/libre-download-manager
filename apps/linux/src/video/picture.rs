//! The picture of a page, which comes from strangers.

use gtk::{gdk, gio, glib};

/// A small file can stand for a picture that does not fit into memory.
const MOST_DOTS: u64 = 24_000_000;

/// `None` if it cannot be shown.
pub async fn decode(base64: String) -> Option<gdk::Texture> {
    let texture = gio::spawn_blocking(move || {
        let content = glib::base64_decode(&base64);
        let (width, height) = size(&content)?;
        if u64::from(width) * u64::from(height) > MOST_DOTS {
            return None;
        }
        gdk::Texture::from_bytes(&glib::Bytes::from_owned(content)).ok()
    });
    texture.await.ok().flatten()
}

/// Of a JPEG, PNG or WebP, as it says itself.
fn size(content: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize, bytes: usize| -> Option<u32> {
        Some(content.get(at..at + bytes)?.iter().fold(0, |value, byte| value << 8 | u32::from(*byte)))
    };
    let little = |at: usize, bytes: usize| -> Option<u32> {
        Some(content.get(at..at + bytes)?.iter().rev().fold(0, |value, byte| value << 8 | u32::from(*byte)))
    };
    if content.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((number(16, 4)?, number(20, 4)?));
    }
    if content.starts_with(b"RIFF") && content.get(8..12) == Some(b"WEBP") {
        return match content.get(12..16)? {
            b"VP8 " => Some((little(26, 2)? & 0x3fff, little(28, 2)? & 0x3fff)),
            b"VP8L" => {
                let bits = little(21, 4)?;
                Some(((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1))
            }
            b"VP8X" => Some((little(24, 3)? + 1, little(27, 3)? + 1)),
            _ => None,
        };
    }
    if !content.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut at = 2;
    loop {
        let marker = number(at, 2)?;
        match marker {
            0xffff => at += 1,
            // Those that begin a picture, without the tables that have numbers in between.
            0xffc0..=0xffcf if !matches!(marker, 0xffc4 | 0xffc8 | 0xffcc) => {
                return Some((number(at + 7, 2)?, number(at + 5, 2)?));
            }
            0xff00.. => at += 2 + number(at + 2, 2)? as usize,
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_tell_their_size() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 0x75, 0x30, 0, 0, 0x75, 0x30]);
        assert_eq!(size(&png), Some((30_000, 30_000)));

        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc4, 0, 3, 9];
        jpeg.extend([0xff, 0xff, 0xc2, 0, 17, 8, 2, 0xd0, 5, 0]);
        assert_eq!(size(&jpeg), Some((1280, 720)));

        let mut webp = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0".to_vec();
        webp.extend([0xff, 4, 0, 0xcf, 2, 0]);
        assert_eq!(size(&webp), Some((1280, 720)));
    }

    #[test]
    fn nonsense_has_no_size() {
        for content in
            [&b""[..], b"GIF89a", b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff\xe0", b"\xff\xd8\0\0\0\0\0\0\0"]
        {
            assert_eq!(size(content), None);
        }
    }
}
