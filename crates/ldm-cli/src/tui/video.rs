//! The part of the form that is about a video.

use ldm_ipc::protocol::error_code;
use ldm_ipc::types::{
    AddRequest, MediaFormat, MediaPreview, MediaRequest, MediaSettings, MediaTools, format,
};

use super::engine::Refusal;
use super::picks::{Pick, Picks};
use crate::output::clean;
use crate::video::{
    address, entry_request, file_name, lack, need, quality_name, subtitle_name, subtitles, whole_percent,
};

const USUAL_HEIGHTS: [u32; 6] = [2160, 1440, 1080, 720, 480, 360];

#[derive(Debug, Default)]
pub enum Video {
    #[default]
    None,
    /// Waits for what is at this address.
    Looking(String),
    Failed(Failed),
    Found(Box<Found>),
}

#[derive(Debug)]
pub struct Failed {
    pub url: String,
    pub needs_tools: bool,
    message: String,
}

/// One of the choices, with a picture or without.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Quality {
    label: String,
    format: MediaFormat,
    max_height: Option<u32>,
}

#[derive(Debug)]
pub struct Found {
    /// That was asked about.
    pub url: String,
    pub preview: MediaPreview,
    qualities: Vec<Quality>,
    quality: usize,
    pub is_compatible: bool,
    languages: Vec<String>,
    pub subtitles: Picks,
    /// Of a playlist.
    pub entries: Picks,
}

impl Failed {
    pub fn new(url: String, refusal: Refusal) -> Self {
        let needs_tools = refusal.code == error_code::NEEDS_TOOLS;
        let mut message = refusal.message;
        if refusal.code == error_code::NEEDS_LOGIN {
            message = format!(
                "{}. Log in there with the browser and use the button of its extension.",
                message.trim_end_matches('.')
            );
        }
        Self { url, needs_tools, message }
    }

    pub fn text(&self, tools: Option<&MediaTools>) -> String {
        match tools.filter(|_| self.needs_tools) {
            Some(tools) if !tools.is_supported => {
                "This computer cannot run the programs that videos need.".into()
            }
            Some(tools) if tools.progress.is_some() => {
                format!("Getting the programs, {}", whole_percent(tools.progress.unwrap_or(0.0)))
            }
            Some(tools) => match &tools.error {
                Some(error) => format!("{}. {}.", clean(error).trim_end_matches('.'), need(tools)),
                None => format!("{}.", need(tools)),
            },
            None => self.message.clone(),
        }
    }
}

/// Whether there is something to get, and nobody is getting it yet.
pub fn can_get(tools: Option<&MediaTools>) -> bool {
    tools.is_some_and(|tools| tools.is_supported && tools.progress.is_none() && tools.download_size > 0)
}

/// Below a video that was found, if it could be better.
pub fn lacks(tools: Option<&MediaTools>) -> Option<String> {
    let tools = tools?;
    match tools.progress {
        Some(progress) => Some(format!("Getting the programs, {}", whole_percent(progress))),
        None => lack(tools).map(|text| format!("{text}.")),
    }
}

impl Found {
    pub fn new(url: String, preview: MediaPreview, settings: &MediaSettings) -> Self {
        let qualities = qualities(&preview, settings.max_height);
        let quality = usual(&qualities, settings);
        let offered = subtitles(&preview);
        let languages: Vec<String> = offered.iter().map(|subtitle| subtitle.language.clone()).collect();
        let subtitles = offered.iter().map(|subtitle| Pick {
            name: match subtitle_name(subtitle) {
                name if name.is_empty() => clean(&subtitle.language),
                name => name,
            },
            note: clean(&subtitle.language),
            is_chosen: settings.subtitles.contains(&subtitle.language),
        });
        let subtitles = Picks::new(subtitles.collect());
        let entries = preview.entries.iter().map(|entry| Pick {
            name: clean(&entry.title),
            note: entry.duration.map(format::duration).unwrap_or_default(),
            is_chosen: true,
        });
        Self {
            url,
            entries: Picks::new(entries.collect()),
            is_compatible: settings.format == MediaFormat::Compatible,
            qualities,
            quality,
            languages,
            subtitles,
            preview,
        }
    }

    pub fn is_list(&self) -> bool {
        self.entries.len() > 0
    }

    pub fn has_picture(&self) -> bool {
        self.qualities[self.quality].format.has_picture()
    }

    pub fn quality(&self) -> &str {
        &self.qualities[self.quality].label
    }

    pub fn change_quality(&mut self, down: bool) {
        let count = self.qualities.len();
        self.quality = (self.quality + if down { 1 } else { count - 1 }) % count;
    }

    /// Of a playlist, nobody knows which ones there are.
    pub fn has_subtitles(&self) -> bool {
        self.subtitles.len() > 0 && self.has_picture()
    }

    pub fn subtitles_text(&self) -> String {
        match self.subtitles.chosen().as_slice() {
            [] => "None".into(),
            chosen => {
                chosen.iter().map(|&index| clean(&self.languages[index])).collect::<Vec<_>>().join(", ")
            }
        }
    }

    pub fn entries_text(&self) -> String {
        format!("{} of {}", self.entries.chosen().len(), self.entries.len())
    }

    fn media(&self, settings: &MediaSettings) -> MediaRequest {
        let quality = &self.qualities[self.quality];
        let has_picture = quality.format.has_picture();
        let chosen = self.subtitles.chosen().into_iter().map(|index| self.languages[index].clone()).collect();
        MediaRequest {
            format: if has_picture && self.is_compatible { MediaFormat::Compatible } else { quality.format },
            max_height: quality.max_height,
            subtitles: match (has_picture, self.is_list()) {
                (false, _) => Vec::new(),
                (true, true) => settings.subtitles.clone(),
                (true, false) => chosen,
            },
            cookies: Vec::new(),
        }
    }

    /// One for each video that is chosen.
    pub fn requests(&self, template: AddRequest, settings: &MediaSettings) -> Vec<AddRequest> {
        let template = AddRequest { media: Some(self.media(settings)), ..template };
        if !self.is_list() {
            let filename = template.filename.clone().or_else(|| file_name(&self.preview.title));
            return vec![AddRequest { url: address(&self.preview, &self.url), filename, ..template }];
        }
        let chosen = self.entries.chosen().into_iter().map(|index| &self.preview.entries[index]);
        chosen.map(|entry| entry_request(entry, template.clone())).collect()
    }
}

/// For a link among others, which nobody has looked at.
pub fn as_in_settings(settings: &MediaSettings) -> MediaRequest {
    MediaRequest {
        format: settings.format,
        max_height: settings.max_height,
        subtitles: settings.subtitles.clone(),
        cookies: Vec::new(),
    }
}

fn qualities(preview: &MediaPreview, wanted: Option<u32>) -> Vec<Quality> {
    let with_size = |name: &str, size: Option<u64>| match size {
        Some(size) => format!("{name} · {}", format::size(size)),
        None => name.to_owned(),
    };
    let picture = |label: String, max_height| Quality { label, format: MediaFormat::Best, max_height };
    let mut choices = Vec::new();
    if !preview.entries.is_empty() {
        let mut heights: Vec<u32> = USUAL_HEIGHTS.into_iter().chain(wanted).collect();
        heights.sort_unstable_by(|one, other| other.cmp(one));
        heights.dedup();
        choices.push(picture("Best".into(), None));
        choices.extend(heights.into_iter().map(|height| picture(format!("{height}p"), Some(height))));
    } else if let Some(best) = preview.qualities.first() {
        choices.push(picture(with_size("Best", best.size), None));
        // Without a height, it is the only one, and the best.
        let known = preview.qualities.iter().filter(|quality| quality.height > 0);
        choices.extend(
            known.map(|quality| {
                picture(with_size(&quality_name(quality), quality.size), Some(quality.height))
            }),
        );
    }
    choices.push(Quality {
        label: with_size("Sound only", preview.audio_size),
        format: MediaFormat::Audio,
        max_height: None,
    });
    choices.push(Quality { label: "Sound only as MP3".into(), format: MediaFormat::Mp3, max_height: None });
    choices
}

/// The best one that is no better than what the settings want, or else the smallest.
fn usual(choices: &[Quality], settings: &MediaSettings) -> usize {
    let has_picture = |choice: &Quality| choice.format.has_picture();
    let index = match (settings.format.has_picture(), settings.max_height) {
        (false, _) => choices.iter().position(|choice| choice.format == settings.format),
        (true, None) => Some(0),
        (true, Some(wanted)) => {
            let fits = |choice: &Quality| choice.max_height.is_some_and(|height| height <= wanted);
            let index = choices.iter().position(fits);
            index.or_else(|| choices.iter().rposition(has_picture))
        }
    };
    index.unwrap_or(0)
}

#[cfg(test)]
pub mod tests {
    use ldm_ipc::types::{MediaEntry, MediaQuality, Subtitle};

    use super::*;

    pub fn film() -> MediaPreview {
        let quality =
            |height, size| MediaQuality { height, fps: 60, is_hdr: height > 1440, size: Some(size) };
        MediaPreview {
            url: "https://v.example/watch".into(),
            title: "Big Buck Bunny".into(),
            author: "Blender".into(),
            site: "Example".into(),
            duration: Some(635),
            qualities: vec![
                quality(2160, 1_270_000_000),
                quality(1080, 310_000_000),
                quality(480, 62_000_000),
            ],
            audio_size: Some(10_000_000),
            subtitles: ["en", "bn"]
                .map(|language| Subtitle { language: language.into(), ..Subtitle::default() })
                .into(),
            ..MediaPreview::default()
        }
    }

    pub fn playlist() -> MediaPreview {
        let entry = |number: u64| MediaEntry {
            url: format!("https://v.example/{number}"),
            title: format!("Lecture {number}"),
            duration: Some(2400 + number * 60),
        };
        MediaPreview {
            title: "Compilers, autumn 2026".into(),
            author: "Example University".into(),
            site: "Example".into(),
            entries: (1..=24).map(entry).collect(),
            ..MediaPreview::default()
        }
    }

    fn found(preview: MediaPreview, settings: &MediaSettings) -> Found {
        Found::new("https://v.example/x".into(), preview, settings)
    }

    #[test]
    fn the_choice_starts_with_the_settings() {
        let of = |format, max_height| {
            let settings = MediaSettings { format, max_height, ..MediaSettings::default() };
            found(film(), &settings).quality().to_owned()
        };
        assert_eq!(of(MediaFormat::Best, None), "Best · 1.3 GB");
        assert_eq!(of(MediaFormat::Best, Some(1080)), "1080p60 · 310.0 MB");
        assert_eq!(of(MediaFormat::Best, Some(720)), "480p60 · 62.0 MB");
        assert_eq!(of(MediaFormat::Compatible, Some(144)), "480p60 · 62.0 MB");
        assert_eq!(of(MediaFormat::Audio, None), "Sound only · 10.0 MB");
        assert_eq!(of(MediaFormat::Mp3, None), "Sound only as MP3");
    }

    #[test]
    fn what_is_chosen_is_asked_for() {
        let settings = MediaSettings {
            format: MediaFormat::Compatible,
            max_height: Some(1080),
            subtitles: vec!["bn".into(), "fr".into()],
            ..MediaSettings::default()
        };
        let mut film = found(film(), &settings);
        let media = film.media(&settings);
        assert_eq!((media.format, media.max_height), (MediaFormat::Compatible, Some(1080)));
        assert_eq!(media.subtitles, ["bn"], "the site has no others");
        while film.has_picture() {
            film.change_quality(true);
        }
        let media = film.media(&settings);
        assert_eq!((media.format, media.subtitles.len()), (MediaFormat::Audio, 0));
        let requests = film.requests(AddRequest::default(), &settings);
        assert_eq!(requests[0].url, "https://v.example/watch");

        let list = found(playlist(), &settings);
        let requests = list.requests(AddRequest::default(), &settings);
        assert_eq!((requests.len(), list.entries_text().as_str()), (24, "24 of 24"));
        assert_eq!(requests[1].filename.as_deref(), Some("Lecture 2"));
        assert_eq!(requests[1].media.as_ref().unwrap().subtitles, ["bn", "fr"]);
    }

    #[test]
    fn a_site_that_tells_little_still_offers_something() {
        let sound = MediaPreview { audio_size: Some(5), ..MediaPreview::default() };
        assert_eq!(found(sound, &MediaSettings::default()).quality(), "Sound only · 5 B");
        let unknown = MediaPreview { qualities: vec![Default::default()], ..MediaPreview::default() };
        let settings = MediaSettings { max_height: Some(720), ..MediaSettings::default() };
        assert_eq!(found(unknown, &settings).quality(), "Best");
    }
}
