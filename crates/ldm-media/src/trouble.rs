//! What yt-dlp complains about, in short sentences that help.

use std::io;

use ldm_engine::files::disk_error;
use ldm_engine::{MediaError, MediaErrorKind as Kind};

const MAX_MESSAGE: usize = 200;
pub const SILENCE: &str = "the site does not answer";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Page,
    Data,
    Processing,
}

/// In the order in which they are tried. The words are those of yt-dlp and of the sites, in lower case.
const KNOWN: [(&[&str], Kind, &str); 21] = [
    (
        &["drm protected", "drm-protected", "known to use drm", "uses drm"],
        Kind::Refused,
        "this video is protected against copying (DRM)",
    ),
    (
        &["not a bot", "not a robot", "captcha"],
        Kind::NeedsLogin,
        "the site wants to know that you are not a robot. Open the video in the browser, log in there, and add it from the browser",
    ),
    (
        &["429", "too many requests", "rate-limit", "rate limit", "try again later"],
        Kind::Transient,
        "the site gets too many requests from here right now. Try again later",
    ),
    (
        &["private video", "video is private", "this video has been set to private", "private playlist"],
        Kind::NeedsLogin,
        "this video is private. Only accounts that it was shared with can see it",
    ),
    (
        &[
            "age-restricted",
            "confirm your age",
            "age restricted",
            "age verification",
            "inappropriate for some",
        ],
        Kind::NeedsLogin,
        "the site shows this only to adults who are logged in",
    ),
    (
        &[
            "in your country",
            "geo restrict",
            "geo-restrict",
            "from your location",
            "in your region",
            "in your location",
            "in your territory",
            "geoblocked",
            "geo-blocked",
            "restricted to",
        ],
        Kind::Refused,
        "this video can be watched in some countries only, and not in yours",
    ),
    (
        &[
            "not currently live",
            "is offline",
            "currently offline",
            "livestream has ended",
            "live event has ended",
        ],
        Kind::Refused,
        "this channel is not live right now",
    ),
    (
        &[
            "premieres in",
            "will begin",
            "will start",
            "has not started",
            "not yet started",
            "has not begun",
            "premiere will",
        ],
        Kind::Refused,
        "this video has not started yet",
    ),
    (
        &[
            "members-only",
            "members only",
            "join this channel",
            "subscribers only",
            "subscriber-only",
            "for subscribers",
        ],
        Kind::NeedsLogin,
        "the site shows this only to paying members who are logged in",
    ),
    (
        &["requires payment", "purchase", "rent this", "requires a premium", "premium account"],
        Kind::NeedsLogin,
        "the site shows this only to those who have paid for it",
    ),
    (
        &[
            "sign in",
            "log in",
            "login required",
            "logged in",
            "logged-in",
            "registered users",
            "--cookies",
            "--username",
            "authentication",
            "http error 401",
            "requires login",
            "needs login",
        ],
        Kind::NeedsLogin,
        "the site shows this only to users who are logged in",
    ),
    (
        &["password protected", "--video-password", "protected by a password"],
        Kind::Refused,
        "this video has a password of its own, which is not supported",
    ),
    (
        &[
            "has been removed",
            "been deleted",
            "was deleted",
            "no longer available",
            "does not exist",
            "video unavailable",
            "video is unavailable",
            "has been terminated",
            "account has been",
            "http error 410",
        ],
        Kind::Refused,
        "this video is not available any more",
    ),
    (&["http error 404"], Kind::Refused, "there is nothing at this address"),
    (
        &["certificate_verify_failed", "certificate verify failed"],
        Kind::Refused,
        "the certificate of the site is not valid",
    ),
    (
        &["proxy authentication", "unable to connect to proxy", "tunnel connection failed", "proxyerror"],
        Kind::Transient,
        "the proxy does not let this through",
    ),
    (
        &[
            "unsupported url",
            "no media found",
            "no video found",
            "no videos found",
            "does not have a video",
            "there is no video",
            "is not a valid url",
        ],
        Kind::NoMedia,
        "there is no video on this page",
    ),
    (
        &["ffmpeg is not installed", "ffmpeg not found", "ffmpeg could not be found"],
        Kind::Refused,
        "this video needs FFmpeg, which is not there",
    ),
    (&["requested format is not available"], Kind::Refused, "the site does not have the video in this form"),
    (
        &[
            "please report this issue",
            "latest version",
            "unable to extract",
            "no video formats found",
            "challenge solving failed",
            "signature extraction failed",
            "failed to extract any player",
        ],
        Kind::Outdated,
        "yt-dlp does not understand this site at the moment",
    ),
    (
        &[
            "timed out",
            "timeout",
            "name or service not known",
            "getaddrinfo",
            "name resolution",
            "nodename nor",
            "unreachable",
            "connection",
            "remote end closed",
            "incompleteread",
            "incomplete read",
            "http error 5",
            "more expected",
            "content too short",
            "bytes missing",
            "eof occurred",
        ],
        Kind::Transient,
        SILENCE,
    ),
];

/// `text` is the last error that yt-dlp has written.
pub fn judge(text: &str, stage: Stage) -> MediaError {
    let words = text.to_lowercase().replace(['’', '‘'], "'");
    let has = |known: &[&str]| known.iter().any(|known| words.contains(known));
    if has(&["no space left", "errno 28", "disk quota", "winerror 112", "not enough space"]) {
        return MediaError::new(Kind::Disk, disk_error(&io::ErrorKind::StorageFull.into()));
    }
    let writes = has(&["unable to open", "unable to create", "unable to write", "unable to rename"]);
    if writes && has(&["permission denied", "errno 13", "read-only", "errno 30", "winerror 5"]) {
        return MediaError::new(Kind::Disk, disk_error(&io::ErrorKind::PermissionDenied.into()));
    }
    if writes && has(&["errno 2]", "no such file"]) {
        return MediaError::new(Kind::Disk, disk_error(&io::ErrorKind::NotConnected.into()));
    }
    if words.contains("postprocessing:") || stage == Stage::Processing {
        return MediaError::new(Kind::Processing, "FFmpeg could not make a file of picture and sound");
    }
    if words.contains("http error 403") {
        return match stage {
            // The addresses of videos hold for some hours only. New ones come with the page.
            Stage::Data | Stage::Processing => {
                MediaError::new(Kind::Transient, "the site refused to send more")
            }
            Stage::Page => MediaError::new(Kind::NeedsLogin, "the site refuses. It may want a login"),
        };
    }
    if let Some((_, kind, message)) = KNOWN.iter().find(|(known, ..)| has(known)) {
        let message = match when(&words) {
            Some(when) if message.contains("not started") => format!("{message}. It begins in {when}"),
            _ => (*message).to_owned(),
        };
        return MediaError::new(*kind, message);
    }
    match (stage, in_own_words(text)) {
        (Stage::Page, Some(message)) => MediaError::new(Kind::Refused, format!("the site says: {message}")),
        (Stage::Page, None) => MediaError::new(Kind::Outdated, "yt-dlp does not understand this page"),
        _ => MediaError::new(Kind::Transient, "the site stopped sending"),
    }
}

/// "2 days" of "this live event will begin in 2 days."
fn when(words: &str) -> Option<String> {
    let (_, rest) = words.split_once("premieres in ").or_else(|| words.split_once(" in "))?;
    let mut parts = rest.split_whitespace();
    let (count, unit) = (parts.next()?, parts.next()?.trim_end_matches(|c: char| !c.is_ascii_alphabetic()));
    let is_unit = ["minute", "hour", "day", "week", "month"].iter().any(|known| unit.starts_with(known));
    (is_unit && count.parse::<u32>().is_ok()).then(|| format!("{count} {unit}"))
}

/// The first sentence, without the name of the extractor, addresses and advice about options.
fn in_own_words(text: &str) -> Option<String> {
    let text = text.trim();
    let text = match text.strip_prefix('[').and_then(|rest| rest.split_once("] ")) {
        // An identifier follows.
        Some((_, rest)) => {
            rest.split_once(": ").map_or(rest, |(id, said)| if id.contains(' ') { rest } else { said })
        }
        None => text,
    };
    let text = text.split(';').next()?.split(" Use --").next()?.split(" (caused by").next()?;
    let words = text.split_whitespace().filter(|word| !word.contains("://"));
    let clean: String = words.collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).collect();
    let end = clean.char_indices().nth(MAX_MESSAGE).map_or(clean.len(), |(index, _)| index);
    let clean = clean[..end].trim_end_matches(['.', ' ', ':']).to_owned();
    (!clean.is_empty()).then_some(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_sites_say() {
        // From yt-dlp and from YouTube itself.
        for (text, kind, message) in [
            (
                "[youtube] a1: Private video. Sign in if you've been granted access to this video",
                Kind::NeedsLogin,
                "private",
            ),
            (
                "[youtube] a1: Sign in to confirm you’re not a bot. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki",
                Kind::NeedsLogin,
                "robot",
            ),
            (
                "[youtube] a1: Sign in to confirm your age. This video may be inappropriate for some users.",
                Kind::NeedsLogin,
                "adults",
            ),
            (
                "[youtube] a1: Join this channel to get access to members-only content like this video",
                Kind::NeedsLogin,
                "paying members",
            ),
            (
                "[youtube] a1: Video unavailable. This video has been removed by the uploader",
                Kind::Refused,
                "any more",
            ),
            (
                "[youtube] a1: Video unavailable. The uploader has not made this video available in your country",
                Kind::Refused,
                "countries",
            ),
            ("[youtube] a1: Premieres in 3 hours", Kind::Refused, "begins in 3 hours"),
            ("[youtube] a1: This live event will begin in 2 days.", Kind::Refused, "begins in 2 days"),
            ("[youtube] a1: This live event will begin in a few moments.", Kind::Refused, "not started yet"),
            ("[twitch:stream] x: The channel is not currently live", Kind::Refused, "not live"),
            ("[x] 1: This video is DRM protected", Kind::Refused, "DRM"),
            (
                "[x] 1: This video is only available for registered users. Use --cookies, --username and --password",
                Kind::NeedsLogin,
                "logged in",
            ),
            (
                "[x] 1: Unable to download webpage: HTTP Error 429: Too Many Requests (caused by <HTTPError 429>)",
                Kind::Transient,
                "too many",
            ),
            (
                "[x] 1: Unable to download webpage: HTTP Error 404: Not Found (caused by <HTTPError 404>)",
                Kind::Refused,
                "nothing at this address",
            ),
            (
                "[x] 1: Unable to download webpage: HTTP Error 403: Forbidden",
                Kind::NeedsLogin,
                "may want a login",
            ),
            (
                "[x] 1: Unable to download webpage: [Errno -2] Name or service not known",
                Kind::Transient,
                "does not answer",
            ),
            ("Unsupported URL: https://example.com/", Kind::NoMedia, "no video"),
            (
                "[x] 1: Unable to extract title; please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= , filling out",
                Kind::Outdated,
                "at the moment",
            ),
            (
                "[x] 1: No video formats found!; please report this issue on  https://github.com",
                Kind::Outdated,
                "at the moment",
            ),
        ] {
            let error = judge(text, Stage::Page);
            assert_eq!(error.kind, kind, "{text}: {error}");
            assert!(error.message.contains(message), "{text}: {error}");
        }
    }

    #[test]
    fn trouble_while_loading() {
        for (text, kind) in [
            ("unable to download video data: HTTP Error 403: Forbidden", Kind::Transient),
            ("unable to write data: [Errno 28] No space left on device", Kind::Disk),
            ("Unable to open file: [Errno 13] Permission denied: '/x/media.mp4.part'", Kind::Disk),
            ("unable to download video data: <urlopen error timed out>", Kind::Transient),
            ("something new", Kind::Transient),
            ("Postprocessing: Conversion failed!", Kind::Processing),
        ] {
            assert_eq!(judge(text, Stage::Data).kind, kind, "{text}");
        }
        assert_eq!(judge("[Errno 28] No space left", Stage::Data).message, "the disk is full");
    }

    #[test]
    fn unknown_words_are_passed_on_without_secrets() {
        let error = judge(
            "[abc] 12: The moon is in the way: https://a.example/?token=s3cret now. Use --moon",
            Stage::Page,
        );
        assert_eq!(error.message, "the site says: The moon is in the way: now");
        let long = judge(&format!("[abc] 12: {}", "ä\u{1b}[31m".repeat(500)), Stage::Page);
        assert!(long.message.chars().count() < 230 && !long.message.contains('\u{1b}'));
        assert_eq!(judge("", Stage::Page).kind, Kind::Outdated);
    }
}
