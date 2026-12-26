//! How yt-dlp is called. Nothing in here comes from a page, except for the names of formats that
//! [`is_plain`] lets through.

use std::ffi::OsString;
use std::path::Path;

use ldm_engine::MediaContext;
use ldm_engine::types::{MediaFormat, MediaRequest, ProxyMode, ProxySettings};

use crate::desk::{Desk, cache};
use crate::process::Call;
use crate::programs::Kit;

/// `media.mp4`, or `media.f137.mp4` for a part.
pub const NAME: &str = "media";
const LONGEST_LINE: usize = 1024 * 1024;
/// A page with all its formats, or a list of a thousand videos, takes one or two.
const LONGEST_ANSWER: usize = 48 * 1024 * 1024;
/// Several connections share a limit, and none of them should get less than this.
const LEAST_PER_FRAGMENT: u64 = 500_000;

const PROXY_VARIABLES: [&str; 4] = ["http_proxy", "https_proxy", "all_proxy", "no_proxy"];

/// What a download reports in lines that begin with [`Download::mark`].
const FACTS: &str = "%(.{id,title,uploader,channel,creator,extractor_key,webpage_url_domain,duration,is_live,ext,\
format_id,height,width,fps,vcodec,acodec,dynamic_range,filesize,filesize_approx,tbr,protocol})j";
const PARTS: &str = "%(requested_formats.:.{format_id,ext,height,width,fps,vcodec,acodec,dynamic_range,filesize,\
filesize_approx,tbr,protocol})j";
const PROGRESS: &str =
    "%(progress.{status,downloaded_bytes,total_bytes,total_bytes_estimate,fragment_index,fragment_count})j";

pub struct Download<'a> {
    pub request: &'a MediaRequest,
    /// Is no argument: yt-dlp would look for fields and variables in its name.
    pub folder: &'a Path,
    /// Nobody else can write a line that begins like this.
    pub mark: &'a str,
    /// [`ldm_engine::MediaFacts::formats`] of the data that is there.
    pub formats: Option<&'a str>,
    pub connections: u32,
    pub speed_limit: u64,
    /// The formats come in many small files. Unknown before the first run.
    pub is_fragmented: bool,
}

fn common(kit: &Kit, desk: &Desk, context: &MediaContext) -> Call {
    let folder = Some(desk.folder().to_owned());
    let mut call = Call { longest_line: LONGEST_LINE, folder, ..Call::default() };
    call.program = kit.yt_dlp.as_ref().map(|tool| tool.path.clone()).unwrap_or_default();
    call.arguments = kit.leading.clone();
    call.arguments.extend(
        [
            "--ignore-config",
            "--no-plugin-dirs",
            "--no-update",
            "--no-remote-components",
            "--no-playlist",
            "--default-search",
            "error",
            "--color",
            "never",
            "--encoding",
            "utf-8",
            "--socket-timeout",
            "20",
            "--extractor-retries",
            "2",
            "--no-js-runtimes",
        ]
        .map(OsString::from),
    );
    let mut add = |option: &str, value: OsString| call.arguments.extend([option.into(), value]);
    if let Some(runtime) = &kit.js_runtime {
        add("--js-runtimes", runtime.clone());
    }
    if let Some(ffmpeg) = &kit.ffmpeg {
        add("--ffmpeg-location", ffmpeg.path.clone().into());
    }
    if let Some(cookies) = desk.cookies() {
        add("--cookies", cookies.into());
    }
    add("--cache-dir", cache(&context.state).into());
    add("--batch-file", desk.address().into());
    if context.proxy.mode == ProxyMode::None {
        add("--proxy", OsString::new());
    }
    call.environment =
        kit.environment.iter().map(|(name, value)| (name.clone(), Some(value.clone()))).collect();
    for name in ["TMPDIR", "TEMP", "TMP"] {
        call.environment.push((name.to_owned(), Some(desk.folder().into())));
    }
    call.environment.push(("YTDLP_NO_PLUGINS".to_owned(), Some("1".into())));
    call.environment.push(("PYTHONUTF8".to_owned(), Some("1".into())));
    call.environment.extend(proxy_variables(&context.proxy));
    call
}

/// A proxy may have a password, so it is no argument. FFmpeg reads the same variables.
pub fn proxy_variables(proxy: &ProxySettings) -> Vec<(String, Option<OsString>)> {
    let value = |name: &str| match (proxy.mode, name) {
        (ProxyMode::None, _) => None,
        (_, "no_proxy") => (!proxy.bypass.is_empty()).then(|| proxy.bypass.join(",").into()),
        _ => Some(proxy.url.trim().into()),
    };
    match proxy.mode {
        ProxyMode::System => Vec::new(),
        ProxyMode::Manual if proxy.url.trim().is_empty() => Vec::new(),
        _ => PROXY_VARIABLES
            .iter()
            .flat_map(|name| [(name.to_string(), value(name)), (name.to_uppercase(), value(name))])
            .collect(),
    }
}

/// FFmpeg would get cookies as arguments, and goes around every proxy that does not speak HTTP.
pub fn keeps_ffmpeg_offline(has_cookies: bool, proxy: &ProxySettings) -> bool {
    let is_foreign = proxy.mode == ProxyMode::Manual
        && !proxy.url.trim().is_empty()
        && !proxy.url.trim().to_ascii_lowercase().starts_with("http://");
    has_cookies || is_foreign
}

pub fn inspect(kit: &Kit, desk: &Desk, context: &MediaContext) -> Call {
    let mut call = common(kit, desk, context);
    call.longest_line = LONGEST_ANSWER;
    call.arguments
        .extend(["--dump-single-json", "--flat-playlist", "--playlist-items", "1:1000"].map(OsString::from));
    call
}

pub fn download(kit: &Kit, desk: &Desk, context: &MediaContext, download: &Download<'_>) -> Call {
    let mut call = common(kit, desk, context);
    let mark = download.mark;
    let (fragments, rate) = share(download.connections, download.speed_limit, download.is_fragmented);
    call.folder = Some(download.folder.to_owned());
    call.arguments.extend(
        [
            // A page can hold several. The others are downloads of their own.
            "--playlist-items",
            "1",
            "--no-quiet",
            "--newline",
            "--progress",
            "--progress-delta",
            "0.25",
            "--continue",
            "--part",
            "--no-mtime",
            "--retries",
            "3",
            "--fragment-retries",
            "5",
            "--file-access-retries",
            "1",
            // A video with holes is worse than another attempt.
            "--abort-on-unavailable-fragments",
            // The other way shows no progress and cannot be continued.
            "--downloader",
            "m3u8:native",
            // Can be played even if the end is missing.
            "--downloader-args",
            "ffmpeg_o:-movflags +frag_keyframe+empty_moov",
        ]
        .map(OsString::from),
    );
    let mut add = |option: &str, value: OsString| call.arguments.extend([option.into(), value]);
    add("--output", format!("{NAME}.%(ext)s").into());
    add("--print", format!("before_dl:{mark}I{FACTS} {PARTS}").into());
    add("--progress-template", format!("download:{mark}P%(info.{{format_id}})j {PROGRESS}").into());
    add("--progress-template", format!("postprocess:{mark}W%(progress.{{status,postprocessor}})j").into());
    add("--print", format!("after_move:{mark}F%(filepath)j").into());
    add("--concurrent-fragments", fragments.to_string().into());
    if rate > 0 {
        add("--limit-rate", rate.to_string().into());
    }
    if keeps_ffmpeg_offline(desk.cookies().is_some(), &context.proxy) {
        add("--match-filters", "!is_live & protocol!^=rtmp".into());
    }
    call.arguments.extend(selection(download.request, kit.ffmpeg.is_some(), download.formats));
    call
}

/// Fragments at once, and the limit for each of them: yt-dlp applies it to every connection.
fn share(connections: u32, limit: u64, is_fragmented: bool) -> (u32, u64) {
    match limit {
        0 => (connections.max(1), 0),
        // A single file would get only a part of the limit.
        _ if !is_fragmented => (1, limit),
        _ => {
            let count = u64::from(connections.max(1)).min(limit / LEAST_PER_FRAGMENT).max(1);
            (count as u32, limit / count)
        }
    }
}

fn selection(request: &MediaRequest, has_ffmpeg: bool, known: Option<&str>) -> Vec<OsString> {
    let mut arguments: Vec<String> = Vec::new();
    let mut add = |values: &[&str]| arguments.extend(values.iter().map(|value| value.to_string()));
    let height = request.max_height.map(|height| format!(":{height}")).unwrap_or_default();
    let has_subtitles = request.format.has_picture() && !request.subtitles.is_empty() && has_ffmpeg;
    let formats = match (request.format, has_ffmpeg) {
        (MediaFormat::Best | MediaFormat::Compatible, true) => "bv*+ba/b",
        (MediaFormat::Best | MediaFormat::Compatible, false) => "b",
        (MediaFormat::Audio | MediaFormat::Mp3, true) => "ba/b",
        (MediaFormat::Audio | MediaFormat::Mp3, false) => "ba",
    };
    // The same as before, or the data that is there would be of no use.
    match known.filter(|known| is_plain(known)) {
        Some(known) => add(&["--format", &format!("{known}/{formats}")]),
        None => add(&["--format", formats]),
    }
    // Without a wish for the container, yt-dlp takes MP4 if it holds the codecs, else WebM or MKV. With one, it
    // takes MKV as soon as it does not know a codec.
    match request.format {
        MediaFormat::Best => {
            if request.max_height.is_some() {
                add(&["--format-sort", &format!("res{height}")]);
            }
        }
        MediaFormat::Compatible => {
            add(&["--format-sort", &format!("vcodec:h264,res{height},lang,quality,fps,acodec:aac")]);
            if has_ffmpeg {
                add(&["--remux-video", "flv>mp4/mov>mp4/m4v>mp4/ts>mp4"]);
            }
        }
        MediaFormat::Audio if has_ffmpeg => {
            add(&["--extract-audio", "--embed-metadata", "--no-embed-chapters", "--no-embed-info-json"]);
        }
        MediaFormat::Audio => {}
        MediaFormat::Mp3 => {
            add(&["--extract-audio", "--audio-format", "mp3", "--audio-quality", "2"]);
            add(&["--embed-metadata", "--no-embed-chapters", "--no-embed-info-json"]);
        }
    }
    if has_subtitles {
        let languages = request.subtitles.join(",");
        add(&["--write-subs", "--write-auto-subs", "--embed-subs", "--sub-format", "vtt/srt/ass/best"]);
        add(&["--sub-langs", &languages]);
    }
    arguments.into_iter().map(Into::into).collect()
}

/// Such as `137+251` or `hls-1080p`. Anything else could mean something to yt-dlp.
fn is_plain(formats: &str) -> bool {
    let is_name = |name: &str| {
        name.bytes().any(|byte| byte.is_ascii_digit())
            && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    formats.len() <= 200 && formats.split('+').all(is_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(request: MediaRequest, has_ffmpeg: bool, known: Option<&str>) -> String {
        let arguments = selection(&request, has_ffmpeg, known);
        arguments.iter().map(|argument| argument.to_str().unwrap()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn formats() {
        let request = |format, max_height| MediaRequest { format, max_height, ..MediaRequest::default() };
        assert_eq!(chosen(request(MediaFormat::Best, None), true, None), "--format bv*+ba/b");
        assert!(
            chosen(request(MediaFormat::Best, Some(1080)), true, None).contains("--format-sort res:1080")
        );
        assert!(chosen(request(MediaFormat::Best, None), false, None).eq("--format b"));
        assert!(
            chosen(request(MediaFormat::Compatible, Some(720)), true, None)
                .contains("--format-sort vcodec:h264,res:720,lang")
        );
        assert!(chosen(request(MediaFormat::Mp3, None), true, None).contains("--audio-format mp3"));
        assert_eq!(chosen(request(MediaFormat::Audio, None), false, None), "--format ba");
    }

    #[test]
    fn formats_that_are_there_already() {
        let known = |known| chosen(MediaRequest::default(), true, Some(known));
        assert!(known("137+251").starts_with("--format 137+251/bv*+ba/b"));
        assert!(known("hls-1080p").starts_with("--format hls-1080p/bv*+ba/b"));
        for strange in ["a-English", "1/all", "b[url^=x]1", "1+", ""] {
            assert!(known(strange).starts_with("--format bv*+ba/b"), "{strange}");
        }
    }

    #[test]
    fn subtitles_go_with_a_picture() {
        let request =
            MediaRequest { subtitles: vec!["en".into(), "pt-BR".into()], ..MediaRequest::default() };
        assert!(chosen(request.clone(), true, None).ends_with("--sub-langs en,pt-BR"));
        assert!(!chosen(request.clone(), false, None).contains("--sub-langs"));
        assert!(
            !chosen(MediaRequest { format: MediaFormat::Mp3, ..request }, true, None).contains("--sub-langs")
        );
    }

    #[test]
    fn connections_share_the_limit() {
        assert_eq!(share(8, 0, false), (8, 0));
        assert_eq!(share(8, 2_000_000, false), (1, 2_000_000));
        assert_eq!(share(8, 2_000_000, true), (4, 500_000));
        assert_eq!(share(8, 100_000, true), (1, 100_000));
        assert_eq!(share(0, 0, true), (1, 0));
    }

    #[test]
    fn proxies() {
        let proxy =
            |mode, url: &str| ProxySettings { mode, url: url.into(), bypass: vec!["a.example".into()] };
        assert!(proxy_variables(&proxy(ProxyMode::System, "")).is_empty());
        assert!(proxy_variables(&proxy(ProxyMode::None, "")).iter().all(|(_, value)| value.is_none()));
        let manual = proxy_variables(&proxy(ProxyMode::Manual, "socks5://u:p@h:1"));
        let value = |name: &str| manual.iter().find(|(key, _)| key == name).unwrap().1.clone().unwrap();
        assert_eq!(
            (value("HTTPS_PROXY"), value("no_proxy")),
            ("socks5://u:p@h:1".into(), "a.example".into())
        );

        assert!(!keeps_ffmpeg_offline(false, &proxy(ProxyMode::Manual, "http://h:1")));
        assert!(keeps_ffmpeg_offline(false, &proxy(ProxyMode::Manual, "socks5://h:1")));
        assert!(!keeps_ffmpeg_offline(false, &proxy(ProxyMode::System, "socks5://h:1")));
        assert!(keeps_ffmpeg_offline(true, &ProxySettings::default()));
    }
}
