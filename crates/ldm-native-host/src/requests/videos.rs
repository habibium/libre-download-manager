//! Videos and sound on web pages, and the programs that fetch them.

use ldm_ipc::protocol::{Add, Empty, GetSettings, InspectMedia, PageParams};
use ldm_ipc::types::{
    AddRequest, Cookie, IfKnown, MediaFormat, MediaPreview, MediaRequest, MediaSettings, MediaTools,
    ToolOrigin,
};
use serde::Deserialize;
use serde_json::json;

use super::answer::{Answer, Problem, Response};
use super::{connect, not_empty, web_address};

/// Long enough for every title. Browsers drop an answer above 1 MB, and there may be 1000 entries.
const LONGEST_TITLE: usize = 300;

#[derive(Deserialize)]
pub struct Page {
    url: String,
    #[serde(default)]
    cookies: Vec<Cookie>,
}

impl Page {
    pub fn inspect(self) -> Answer {
        let params = PageParams { url: web_address(self.url)?, cookies: self.cookies };
        let preview = connect()?.call::<InspectMedia>(params)?;
        Ok(Response::with(json!({"video": describe(&preview)})))
    }
}

/// Without the picture, which the page shows already.
fn describe(preview: &MediaPreview) -> serde_json::Value {
    let entries = preview.entries.iter().map(|entry| json!({"url": entry.url, "title": cut(&entry.title)}));
    let qualities = preview.qualities.iter().map(|quality| {
        json!({"height": quality.height, "fps": quality.fps, "isHdr": quality.is_hdr, "size": quality.size})
    });
    json!({
        "url": preview.url,
        "title": cut(&preview.title),
        "author": cut(&preview.author),
        "site": cut(&preview.site),
        "duration": preview.duration,
        "isLive": preview.is_live,
        "qualities": qualities.collect::<Vec<_>>(),
        "audioSize": preview.audio_size,
        "entries": entries.collect::<Vec<_>>(),
    })
}

fn cut(text: &str) -> String {
    text.chars().take(LONGEST_TITLE).collect()
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// Picture and sound, in the kind of file that the user has chosen in the app.
    #[default]
    Best,
    Audio,
    Mp3,
}

impl Format {
    pub fn request(
        self,
        height: Option<u32>,
        cookies: Vec<Cookie>,
        settings: &MediaSettings,
    ) -> MediaRequest {
        let format = match self {
            Self::Best if settings.format == MediaFormat::Compatible => MediaFormat::Compatible,
            Self::Best => MediaFormat::Best,
            Self::Audio => MediaFormat::Audio,
            Self::Mp3 => MediaFormat::Mp3,
        };
        MediaRequest { format, max_height: height, subtitles: settings.subtitles.clone(), cookies }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    url: String,
    format: Format,
    height: Option<u32>,
    #[serde(default)]
    cookies: Vec<Cookie>,
    referrer: Option<String>,
    /// For what has no title of its own, such as a stream.
    filename: Option<String>,
    /// Although it is in the list.
    #[serde(default)]
    again: bool,
}

impl Video {
    pub fn add(self) -> Answer {
        let url = web_address(self.url)?;
        let mut client = connect()?;
        let settings = client.call::<GetSettings>(Empty {})?.media;
        let request = AddRequest {
            filename: not_empty(self.filename),
            referrer: not_empty(self.referrer),
            media: Some(self.format.request(self.height, self.cookies, &settings)),
            if_known: if self.again { IfKnown::Add } else { IfKnown::Refuse },
            ..AddRequest::new(url)
        };
        let info = client.call::<Add>(request)?;
        Ok(Response::with(json!({"id": info.id})))
    }
}

pub fn tools(tools: &MediaTools) -> Response {
    let missing = tools.tools.iter().filter(|tool| tool.is_required && tool.origin == ToolOrigin::Missing);
    Response::with(json!({"tools": {
        "isSupported": tools.is_supported,
        "isReady": tools.is_ready,
        "missing": missing.map(|tool| &tool.name).collect::<Vec<_>>(),
        "size": tools.download_size,
        "progress": tools.progress,
    }}))
    .noting(tools.error.as_deref().map(Problem::from))
}

#[cfg(test)]
mod tests {
    use ldm_ipc::types::{MediaEntry, MediaTool};

    use super::super::Request;
    use super::super::tests::parse;
    use super::*;

    #[test]
    fn a_format_follows_the_settings_where_the_browser_leaves_it_open() {
        let settings = MediaSettings {
            format: MediaFormat::Compatible,
            subtitles: vec!["bn".into()],
            max_height: Some(480),
            ..MediaSettings::default()
        };
        let best = Format::Best.request(None, Vec::new(), &settings);
        assert_eq!((best.format, best.max_height), (MediaFormat::Compatible, None));
        assert_eq!(best.subtitles, ["bn"]);
        assert_eq!(Format::Mp3.request(None, Vec::new(), &settings).format, MediaFormat::Mp3);
        let settings = MediaSettings { format: MediaFormat::Mp3, ..settings };
        assert_eq!(Format::Best.request(Some(720), Vec::new(), &settings).format, MediaFormat::Best);
    }

    #[test]
    fn cookies_travel_as_records() {
        let Some(Request::Inspect(page)) = parse(
            r#"{"type":"inspect","url":"https://e.com","cookies":[{"domain":".e.com","path":"/","name":"a",
                "value":"1","secure":true,"expires":9}]}"#,
        ) else {
            panic!("not parsed")
        };
        assert_eq!((page.cookies[0].domain.as_str(), page.cookies[0].expires), (".e.com", Some(9)));
    }

    #[test]
    fn a_preview_fits_into_an_answer() {
        let entry =
            MediaEntry { url: "https://e.com/watch".into(), title: "ä".repeat(5_000), duration: None };
        let preview = MediaPreview {
            thumbnail: Some("A".repeat(700_000)),
            entries: vec![entry; 1_000],
            ..MediaPreview::default()
        };
        assert!(describe(&preview).to_string().len() < 900_000);
    }

    #[test]
    fn only_required_programs_are_missing() {
        let tool = |name: &str, is_required, origin| MediaTool {
            name: name.into(),
            is_required,
            origin,
            ..MediaTool::default()
        };
        let state = MediaTools {
            is_supported: true,
            tools: vec![
                tool("yt-dlp", true, ToolOrigin::Missing),
                tool("FFmpeg", true, ToolOrigin::System),
                tool("QuickJS", false, ToolOrigin::Missing),
            ],
            download_size: 5,
            error: Some("no network".into()),
            ..MediaTools::default()
        };
        assert_eq!(
            json!(tools(&state)),
            json!({"ok": true, "error": "no network", "tools": {"isSupported": true, "isReady": false,
                "missing": ["yt-dlp"], "size": 5, "progress": null}})
        );
    }
}
