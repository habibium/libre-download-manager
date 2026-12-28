//! What yt-dlp tells about a page, and what of it matters to the user.

use std::collections::BTreeMap;

use ldm_engine::types::{MediaEntry, MediaPreview, MediaQuality, Subtitle};
use ldm_engine::{MediaFacts, MediaFound};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::progress::MOST;

const MAX_ENTRIES: usize = 1000;
const MAX_INNER_LISTS: usize = 6;
const MAX_TEXT: usize = 500;
const MAX_SUBTITLES: usize = 200;
/// YouTube translates into every language there is.
const MANY_AUTOMATIC: usize = 10;
const NO_SUBTITLES: [&str; 5] = ["live_chat", "danmaku", "comments", "rechat", "live_chat_replay"];
/// Wide enough for a preview, and seldom larger than what fits into it.
const THUMBNAIL_WIDTH: f64 = 640.0;

/// Any of it may be missing, null, or of another type than expected.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Page {
    #[serde(rename = "_type", deserialize_with = "text")]
    kind: String,
    #[serde(deserialize_with = "text")]
    title: String,
    #[serde(deserialize_with = "text")]
    uploader: String,
    #[serde(deserialize_with = "text")]
    channel: String,
    #[serde(deserialize_with = "text")]
    creator: String,
    #[serde(deserialize_with = "text")]
    extractor_key: String,
    #[serde(deserialize_with = "text")]
    ie_key: String,
    #[serde(deserialize_with = "text")]
    webpage_url_domain: String,
    #[serde(deserialize_with = "address")]
    webpage_url: String,
    #[serde(deserialize_with = "address")]
    url: String,
    #[serde(deserialize_with = "number")]
    duration: Option<f64>,
    #[serde(deserialize_with = "flag")]
    is_live: bool,
    #[serde(deserialize_with = "address")]
    thumbnail: String,
    #[serde(deserialize_with = "list")]
    thumbnails: Vec<Thumbnail>,
    #[serde(deserialize_with = "list")]
    formats: Vec<Format>,
    #[serde(deserialize_with = "map")]
    subtitles: BTreeMap<String, Value>,
    #[serde(deserialize_with = "map")]
    automatic_captions: BTreeMap<String, Value>,
    #[serde(deserialize_with = "list")]
    entries: Vec<Page>,
    #[serde(deserialize_with = "text")]
    pub ext: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Thumbnail {
    #[serde(deserialize_with = "address")]
    url: String,
    #[serde(deserialize_with = "number")]
    width: Option<f64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Format {
    #[serde(deserialize_with = "text")]
    pub format_id: String,
    #[serde(deserialize_with = "address")]
    url: String,
    /// `none` if there is no picture, and empty if yt-dlp does not know.
    #[serde(deserialize_with = "text")]
    vcodec: String,
    #[serde(deserialize_with = "text")]
    acodec: String,
    #[serde(deserialize_with = "number")]
    width: Option<f64>,
    #[serde(deserialize_with = "number")]
    height: Option<f64>,
    #[serde(deserialize_with = "number")]
    fps: Option<f64>,
    #[serde(deserialize_with = "text")]
    dynamic_range: String,
    #[serde(deserialize_with = "number")]
    filesize: Option<f64>,
    #[serde(deserialize_with = "number")]
    filesize_approx: Option<f64>,
    /// Thousands of bits per second.
    #[serde(deserialize_with = "number")]
    tbr: Option<f64>,
    #[serde(deserialize_with = "text")]
    protocol: String,
}

fn number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    let number = match Value::deserialize(deserializer)? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    };
    Ok(number.filter(|number: &f64| number.is_finite() && *number > 0.0))
}

fn flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(deserializer)? == Value::Bool(true))
}

/// Short, in one line and without control characters.
fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = match Value::deserialize(deserializer)? {
        Value::String(text) => text,
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    };
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(words.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect())
}

fn address<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let address = Option::<Value>::deserialize(deserializer)?;
    let address = address.as_ref().and_then(Value::as_str).and_then(|text| url::Url::parse(text.trim()).ok());
    Ok(address.filter(|url| matches!(url.scheme(), "http" | "https")).map(Into::into).unwrap_or_default())
}

/// Without those that are something else entirely.
fn list<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    let Value::Array(values) = Value::deserialize(deserializer)? else { return Ok(Vec::new()) };
    Ok(values.into_iter().filter_map(|value| serde_json::from_value(value).ok()).collect())
}

fn map<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, Value>, D::Error> {
    let Value::Object(values) = Value::deserialize(deserializer)? else { return Ok(BTreeMap::new()) };
    Ok(values.into_iter().collect())
}

impl Format {
    fn has_picture(&self) -> bool {
        self.vcodec != "none"
    }

    fn has_sound(&self) -> bool {
        self.acodec != "none"
    }

    /// As people call it: a tall video of a phone with 1080 × 1920 is 1080p as well.
    fn lines(&self) -> u32 {
        match (self.width, self.height) {
            (Some(width), Some(height)) => width.min(height) as u32,
            (_, height) => height.unwrap_or(0.0) as u32,
        }
    }

    pub fn size(&self, duration: Option<f64>) -> Option<u64> {
        let by_rate = || Some(self.tbr? * 1000.0 / 8.0 * duration?);
        self.filesize
            .or(self.filesize_approx)
            .or_else(by_rate)
            .filter(|size| *size <= MOST)
            .map(|size| size as u64)
    }

    pub fn is_fragmented(&self) -> bool {
        !self.protocol.starts_with("http") || self.protocol.contains("dash")
    }

    fn is_hdr(&self) -> bool {
        !matches!(self.dynamic_range.as_str(), "" | "SDR")
    }
}

impl Page {
    fn site(&self) -> String {
        let key = if self.extractor_key.is_empty() { &self.ie_key } else { &self.extractor_key };
        const NAMES: [(&str, &str); 18] = [
            ("Youtube", "YouTube"),
            ("Vimeo", "Vimeo"),
            ("Dailymotion", "Dailymotion"),
            ("Twitch", "Twitch"),
            ("Twitter", "X"),
            ("TikTok", "TikTok"),
            ("Instagram", "Instagram"),
            ("Facebook", "Facebook"),
            ("Reddit", "Reddit"),
            ("Soundcloud", "SoundCloud"),
            ("Bandcamp", "Bandcamp"),
            ("BiliBili", "Bilibili"),
            ("Archive", "Internet Archive"),
            ("PeerTube", "PeerTube"),
            ("ARD", "ARD"),
            ("ZDF", "ZDF"),
            ("BBC", "BBC"),
            ("Arte", "ARTE"),
        ];
        match NAMES.iter().find(|(start, _)| key.starts_with(start)) {
            Some((_, name)) => (*name).to_owned(),
            None => self.webpage_url_domain.trim_start_matches("www.").to_owned(),
        }
    }

    fn author(&self) -> String {
        let names = [&self.channel, &self.uploader, &self.creator];
        names.into_iter().find(|name| !name.is_empty()).cloned().unwrap_or_default()
    }

    /// The addresses of lists within this one, if it holds nothing else and yt-dlp has not looked into them.
    pub fn inner_lists(&self) -> Vec<String> {
        let is_list = |entry: &Page| entry.is_unread_list();
        if self.entries.is_empty() || !self.entries.iter().all(is_list) {
            return Vec::new();
        }
        self.entries.iter().take(MAX_INNER_LISTS).map(|entry| entry.url.clone()).collect()
    }

    fn is_unread_list(&self) -> bool {
        self.entries.is_empty() && self.formats.is_empty() && self.ie_key == "YoutubeTab"
    }

    /// Those of `lists` take the place of its own.
    pub fn replace_entries(&mut self, lists: Vec<Page>) {
        self.entries = lists;
    }

    /// Its videos, with those of the lists in it: a channel has one for videos and another for streams.
    fn videos(&self) -> Vec<&Page> {
        let mut videos = Vec::new();
        for entry in &self.entries {
            match entry.entries.is_empty() {
                true if entry.is_unread_list() || entry.kind.ends_with("playlist") => {}
                true => videos.push(entry),
                false => videos.extend(entry.videos()),
            }
        }
        videos
    }

    /// Of a page that was read for `address`. `None` if there is nothing on it.
    pub fn preview(mut self, address: &str, has_ffmpeg: bool) -> Option<MediaFound> {
        let is_list = self.kind.ends_with("playlist") || !self.entries.is_empty();
        if is_list && self.entries.len() == 1 && !self.entries[0].formats.is_empty() {
            // The only video on a page.
            let list = std::mem::take(&mut self);
            let mut only = list.entries.into_iter().next()?;
            only.webpage_url = list.webpage_url;
            only.title = if only.title.is_empty() { list.title } else { only.title };
            self = only;
        } else if is_list {
            return self.preview_of_list(address);
        }
        if self.formats.is_empty() {
            return None;
        }
        let url = if self.webpage_url.is_empty() { address.to_owned() } else { self.webpage_url.clone() };
        let sound = self.formats.iter().rfind(|format| format.has_sound() && !format.has_picture());
        let audio_size = sound.and_then(|sound| sound.size(self.duration));
        let preview = MediaPreview {
            url,
            title: self.title.clone(),
            author: self.author(),
            site: self.site(),
            duration: self.duration.map(|seconds| seconds as u64),
            is_live: self.is_live,
            thumbnail: None,
            qualities: self.qualities(audio_size, has_ffmpeg),
            audio_size,
            subtitles: if has_ffmpeg { self.subtitles() } else { Vec::new() },
            entries: Vec::new(),
        };
        Some(MediaFound { preview, thumbnails: self.thumbnails() })
    }

    fn preview_of_list(&self, address: &str) -> Option<MediaFound> {
        let entry = |entry: &Page| {
            let hidden = ["[Private video]", "[Deleted video]"];
            let own = [&entry.webpage_url, &entry.url].into_iter().find(|url| {
                // One without a page of its own.
                !url.is_empty() && **url != self.webpage_url
            });
            let url =
                own.or_else(|| entry.formats.iter().map(|format| &format.url).rfind(|url| !url.is_empty()))?;
            (!hidden.contains(&entry.title.as_str())).then(|| MediaEntry {
                url: url.clone(),
                title: entry.title.clone(),
                duration: entry.duration.map(|seconds| seconds as u64),
            })
        };
        let videos = self.videos();
        let entries: Vec<MediaEntry> =
            videos.iter().filter_map(|video| entry(video)).take(MAX_ENTRIES).collect();
        if entries.is_empty() {
            return None;
        }
        let first = videos.first().map(|video| video.thumbnails()).unwrap_or_default();
        let own = self.thumbnails();
        let preview = MediaPreview {
            url: if self.webpage_url.is_empty() { address.to_owned() } else { self.webpage_url.clone() },
            title: self.title.clone(),
            author: self.author(),
            site: self.site(),
            entries,
            ..MediaPreview::default()
        };
        Some(MediaFound { preview, thumbnails: if own.is_empty() { first } else { own } })
    }

    /// yt-dlp sorts the formats, the best last.
    fn qualities(&self, sound: Option<u64>, has_ffmpeg: bool) -> Vec<MediaQuality> {
        let mut best: BTreeMap<u32, &Format> = BTreeMap::new();
        let is_usable = |format: &&Format| format.has_picture() && (has_ffmpeg || format.has_sound());
        for format in self.formats.iter().filter(is_usable) {
            best.insert(format.lines(), format);
        }
        // Without a height only if there is nothing better to choose by.
        if best.len() > 1 {
            best.remove(&0);
        }
        let quality = |(height, format): (u32, &Format)| MediaQuality {
            height,
            fps: format.fps.unwrap_or(0.0).round() as u32,
            is_hdr: format.is_hdr(),
            size: format
                .size(self.duration)
                .map(|size| if format.has_sound() { size } else { size + sound.unwrap_or(0) }),
        };
        best.into_iter().rev().map(quality).collect()
    }

    fn subtitles(&self) -> Vec<Subtitle> {
        let subtitle = |(language, forms): (&String, &Value), is_automatic: bool| {
            let name = forms.as_array()?.iter().find_map(|form| form.get("name")?.as_str());
            let name: String =
                name.unwrap_or(language).chars().filter(|c| !c.is_control()).take(100).collect();
            let is_known = !NO_SUBTITLES.contains(&language.as_str()) && language.len() <= 35;
            is_known.then(|| Subtitle { language: language.clone(), name, is_automatic })
        };
        let written = self.subtitles.iter().filter_map(|entry| subtitle(entry, false));
        let is_original = |language: &str| language.ends_with("-orig");
        let has_original = self.automatic_captions.keys().any(|language| is_original(language));
        let automatic = self.automatic_captions.iter().filter(|(language, _)| match has_original {
            true => is_original(language),
            false => self.automatic_captions.len() <= MANY_AUTOMATIC,
        });
        let automatic = automatic.filter_map(|entry| subtitle(entry, true));
        written.chain(automatic).take(MAX_SUBTITLES).collect()
    }

    /// JPEG first, which every system can show, and of these the ones with a suitable size.
    fn thumbnails(&self) -> Vec<String> {
        let is_jpeg = |url: &str| {
            let path = url.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
            path.ends_with(".jpg") || path.ends_with(".jpeg")
        };
        let mut known: Vec<(bool, u64, &String)> = self
            .thumbnails
            .iter()
            .filter(|thumbnail| !thumbnail.url.is_empty())
            .map(|thumbnail| {
                // Too small is worse than too large.
                let width = thumbnail.width.unwrap_or(THUMBNAIL_WIDTH * 2.0);
                let distance = if width < THUMBNAIL_WIDTH {
                    (THUMBNAIL_WIDTH - width) * 4.0
                } else {
                    width - THUMBNAIL_WIDTH
                };
                (!is_jpeg(&thumbnail.url), distance as u64, &thumbnail.url)
            })
            .collect();
        known.sort_by_key(|(is_other, distance, _)| (*is_other, *distance));
        let mut urls: Vec<String> = known.into_iter().map(|(.., url)| url.clone()).collect();
        if !self.thumbnail.is_empty() && !urls.contains(&self.thumbnail) {
            urls.insert(usize::from(!is_jpeg(&self.thumbnail) && !urls.is_empty()), self.thumbnail.clone());
        }
        urls
    }

    /// `parts` are the formats that make the file, or empty if a single one does.
    pub fn facts(&self, whole: &Format, parts: &[Format], wants_picture: bool, is_mp3: bool) -> MediaFacts {
        let parts = if parts.is_empty() { std::slice::from_ref(whole) } else { parts };
        let picture = parts.iter().find(|format| format.has_picture()).filter(|_| wants_picture);
        let sound = parts.iter().rfind(|format| format.has_sound());
        let mut quality = Vec::new();
        if let Some(picture) = picture {
            let fps = picture.fps.unwrap_or(0.0).round() as u32;
            let fps = if fps > 30 { fps.to_string() } else { String::new() };
            let hdr = if picture.is_hdr() { " HDR" } else { "" };
            if picture.lines() > 0 {
                quality.push(format!("{}p{fps}{hdr}", picture.lines()));
            }
            quality.extend(codec(&picture.vcodec));
        }
        match (is_mp3, sound) {
            (true, _) => quality.push("MP3".to_owned()),
            (false, Some(sound)) => quality.extend(codec(&sound.acodec)),
            _ => {}
        }
        MediaFacts {
            title: self.title.clone(),
            author: self.author(),
            site: self.site(),
            duration: self.duration.map(|seconds| seconds as u64),
            quality: quality.join(" · "),
            is_live: self.is_live,
            formats: parts.iter().map(|format| format.format_id.as_str()).collect::<Vec<_>>().join("+"),
            extension: if is_mp3 { "mp3".to_owned() } else { self.ext.clone() },
        }
    }

    pub fn duration(&self) -> Option<f64> {
        self.duration
    }

    pub fn is_live(&self) -> bool {
        self.is_live
    }
}

/// The name that people know, or `None` if there is no telling.
fn codec(code: &str) -> Option<String> {
    const NAMES: [(&str, &str); 20] = [
        ("avc", "H.264"),
        ("h264", "H.264"),
        ("hev", "H.265"),
        ("hvc", "H.265"),
        ("h265", "H.265"),
        ("dvh", "H.265"),
        ("vp09", "VP9"),
        ("vp9", "VP9"),
        ("vp8", "VP8"),
        ("vp08", "VP8"),
        ("av01", "AV1"),
        ("av1", "AV1"),
        ("mp4a", "AAC"),
        ("aac", "AAC"),
        ("opus", "Opus"),
        ("vorbis", "Vorbis"),
        ("mp3", "MP3"),
        ("ac-3", "AC-3"),
        ("ec-3", "E-AC-3"),
        ("flac", "FLAC"),
    ];
    let code = code.to_ascii_lowercase();
    NAMES.iter().find(|(start, _)| code.starts_with(start)).map(|(_, name)| (*name).to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn preview(page: Value) -> Option<MediaFound> {
        serde_json::from_value::<Page>(page).unwrap().preview("https://a.example/asked", true)
    }

    fn video() -> Value {
        json!({
            "title": "A\u{0007} title\nin  two lines", "channel": "Someone", "uploader": "x", "extractor_key": "Youtube",
            "duration": 100.4, "is_live": false, "webpage_url": "https://www.youtube.com/watch?v=1",
            "thumbnail": "https://i.example/max.webp",
            "thumbnails": [
                { "url": "https://i.example/small.jpg", "width": 120 },
                { "url": "https://i.example/huge.jpg", "width": 1920 },
                { "url": "https://i.example/good.jpg?x=1", "width": 640 },
                { "url": "https://i.example/good.webp", "width": 640 },
                { "url": "file:///etc/passwd", "width": 640 }
            ],
            "formats": [
                { "format_id": "sb0", "vcodec": "none", "acodec": "none", "height": 90, "width": 160 },
                { "format_id": "233", "vcodec": null, "acodec": null, "protocol": "m3u8_native" },
                { "format_id": "139", "vcodec": "none", "acodec": "mp4a.40.5", "filesize": 500_000 },
                { "format_id": "251", "vcodec": "none", "acodec": "opus", "filesize": 1_000_000 },
                { "format_id": "18", "vcodec": "avc1.42001E", "acodec": "mp4a.40.2", "height": 360, "width": 640, "fps": 25, "filesize_approx": 7_000_000 },
                { "format_id": "136", "vcodec": "avc1", "acodec": "none", "height": 720, "width": 1280, "fps": 25, "filesize": 9 },
                { "format_id": "247", "vcodec": "vp9", "acodec": "none", "height": 720, "width": 1280, "fps": 25, "tbr": 1600 },
                { "format_id": "337", "vcodec": "vp9.2", "acodec": "none", "height": 1920, "width": 1080, "fps": 59.94, "dynamic_range": "HDR10", "filesize": null }
            ],
            "subtitles": { "de": [{ "ext": "vtt", "name": "Deutsch" }], "live_chat": [{ "ext": "json" }] },
            "automatic_captions": { "en-orig": [{ "name": "English (Original)" }], "fr": [{ "name": "French" }] }
        })
    }

    #[test]
    fn a_video() {
        let MediaFound { preview, thumbnails } = preview(video()).unwrap();
        assert_eq!((preview.title.as_str(), preview.author.as_str()), ("A title in two lines", "Someone"));
        assert_eq!((preview.site.as_str(), preview.duration), ("YouTube", Some(100)));
        assert_eq!(preview.url, "https://www.youtube.com/watch?v=1");
        let quality = |height, fps, is_hdr, size| MediaQuality { height, fps, is_hdr, size };
        assert_eq!(
            preview.qualities,
            [
                quality(1080, 60, true, None),
                quality(720, 25, false, Some(21_080_000)),
                quality(360, 25, false, Some(7_000_000)),
            ]
        );
        assert_eq!(preview.audio_size, Some(1_000_000));
        let languages: Vec<_> = preview
            .subtitles
            .iter()
            .map(|s| (s.language.as_str(), s.name.as_str(), s.is_automatic))
            .collect();
        assert_eq!(languages, [("de", "Deutsch", false), ("en-orig", "English (Original)", true)]);
        assert_eq!(thumbnails[0], "https://i.example/good.jpg?x=1");
        assert!(thumbnails.iter().all(|url| url.starts_with("https:")) && thumbnails.len() == 5);
    }

    #[test]
    fn without_ffmpeg_only_what_has_both() {
        let page: Page = serde_json::from_value(video()).unwrap();
        let found = page.preview("https://a.example/", false).unwrap();
        assert_eq!(found.preview.qualities.iter().map(|q| q.height).collect::<Vec<_>>(), [360]);
        assert!(found.preview.subtitles.is_empty());
    }

    #[test]
    fn a_list() {
        let found = preview(json!({
            "_type": "playlist", "title": "Many", "extractor_key": "YoutubeTab", "uploader": "Someone",
            "webpage_url": "https://www.youtube.com/playlist?list=1",
            "entries": [
                { "_type": "url", "url": "https://www.youtube.com/watch?v=1", "title": "One", "duration": 5,
                  "thumbnails": [{ "url": "https://i.example/1.jpg", "width": 300 }] },
                null,
                { "_type": "url", "url": "https://www.youtube.com/watch?v=2", "title": "[Private video]" },
                { "_type": "url", "url": "javascript:alert(1)", "title": "Bad" },
                { "_type": "url", "url": "https://www.youtube.com/watch?v=3", "title": null, "duration": null },
                { "title": "On the page itself", "webpage_url": "https://www.youtube.com/playlist?list=1",
                  "formats": [{ "url": "https://cdn.example/a.mp4" }] }
            ]
        }));
        let MediaFound { preview, thumbnails } = found.unwrap();
        assert_eq!((preview.title.as_str(), preview.site.as_str()), ("Many", "YouTube"));
        let urls: Vec<&str> = preview.entries.iter().map(|entry| entry.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://www.youtube.com/watch?v=1",
                "https://www.youtube.com/watch?v=3",
                "https://cdn.example/a.mp4"
            ]
        );
        assert!(preview.qualities.is_empty());
        assert_eq!(thumbnails, ["https://i.example/1.jpg"]);
    }

    #[test]
    fn a_channel() {
        let video =
            |id: &str| json!({ "_type": "url", "url": format!("https://a.example/{id}"), "title": id });
        let list =
            |entries: Value| json!({ "_type": "playlist", "title": "Blender - Videos", "entries": entries });
        let unread = json!({ "_type": "url", "ie_key": "YoutubeTab", "url": "https://a.example/list" });
        let channel = json!({
            "_type": "playlist", "title": "Blender",
            "entries": [list(json!([video("1"), video("2")])), list(json!([])), list(json!([video("3")])), unread],
        });
        let titles: Vec<String> =
            preview(channel).unwrap().preview.entries.into_iter().map(|entry| entry.title).collect();
        assert_eq!(titles, ["1", "2", "3"]);

        let lists: Page = serde_json::from_value(json!({ "entries": vec![unread; 9] })).unwrap();
        assert_eq!(lists.inner_lists(), ["https://a.example/list"; 6]);
    }

    #[test]
    fn a_list_of_one_and_of_nothing() {
        let only = json!({ "formats": [{ "url": "https://a.example/v.mp4", "vcodec": null }], "title": "V" });
        let list = |entries: Value| json!({ "_type": "playlist", "webpage_url": "https://a.example/page", "entries": entries });
        let found = preview(list(json!([only]))).unwrap().preview;
        assert_eq!((found.url.as_str(), found.title.as_str()), ("https://a.example/page", "V"));
        assert_eq!(found.qualities.len(), 1);
        assert!(found.entries.is_empty());
        assert!(preview(list(json!([]))).is_none());
        assert!(preview(json!({ "title": "x" })).is_none());
    }

    #[test]
    fn nonsense_does_no_harm() {
        let found = preview(json!({
            "title": ["a"], "duration": "NaN", "is_live": "yes", "thumbnails": { "a": 1 }, "subtitles": [1],
            "formats": ["x", 5, { "height": -3, "filesize": "many", "vcodec": {} }, { "height": 1e300, "tbr": 1e300 }]
        }));
        let preview = found.unwrap().preview;
        assert_eq!((preview.title.as_str(), preview.duration, preview.is_live), ("", None, false));
        assert_eq!(preview.qualities.len(), 1);
    }

    #[test]
    fn what_was_chosen() {
        let format = |value: Value| serde_json::from_value::<Format>(value).unwrap();
        let page: Page = serde_json::from_value(json!({ "title": "T", "ext": "webm" })).unwrap();
        let picture = format(
            json!({ "format_id": "303", "vcodec": "vp9", "acodec": "none", "height": 1080, "width": 1920, "fps": 60 }),
        );
        let sound = format(json!({ "format_id": "251", "vcodec": "none", "acodec": "opus" }));
        let whole = Format::default();
        let facts = page.facts(&whole, &[picture.clone(), sound.clone()], true, false);
        assert_eq!((facts.quality.as_str(), facts.formats.as_str()), ("1080p60 · VP9 · Opus", "303+251"));
        let facts = page.facts(&sound, &[], false, true);
        assert_eq!((facts.quality.as_str(), facts.extension.as_str()), ("MP3", "mp3"));
        let facts = page.facts(&format(json!({ "format_id": "mp4" })), &[], true, false);
        assert_eq!((facts.quality.as_str(), facts.formats.as_str()), ("", "mp4"));
    }
}
