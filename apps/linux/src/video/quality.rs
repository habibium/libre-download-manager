//! In which quality to fetch a video.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use ldm_ipc::types::{MediaFormat, MediaPreview, MediaQuality, MediaRequest, MediaSettings, format};

/// To choose from while nobody knows what a page has.
const HEIGHTS: [u32; 7] = [2160, 1440, 1080, 720, 480, 360, 240];
/// More pictures per second than films have, which is worth a word.
const MANY_PICTURES: u32 = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Quality {
    label: String,
    kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Best,
    UpTo(u32),
    Sound,
    Mp3,
}

/// "1080p60 HDR"
fn name(quality: &MediaQuality) -> Option<String> {
    // Some sites do not tell it, and then there is only this one.
    (quality.height > 0).then(|| {
        let fps = if quality.fps > MANY_PICTURES { quality.fps.to_string() } else { String::new() };
        let hdr = if quality.is_hdr { " HDR" } else { "" };
        format!("{}p{fps}{hdr}", quality.height)
    })
}

fn labelled(name: &str, facts: [Option<String>; 2]) -> String {
    let facts = facts.into_iter().flatten().filter(|fact| !fact.is_empty());
    [name.to_owned()].into_iter().chain(facts).collect::<Vec<_>>().join(" · ")
}

fn sound(size: Option<u64>) -> [Quality; 2] {
    [
        Quality { label: labelled("Sound only", [size.map(format::size), None]), kind: Kind::Sound },
        Quality { label: "Sound only as MP3".into(), kind: Kind::Mp3 },
    ]
}

/// What a page has, the best first.
fn offered(preview: &MediaPreview) -> Vec<Quality> {
    let size = |quality: &MediaQuality| quality.size.map(format::size);
    let mut qualities = Vec::new();
    if let [best, others @ ..] = preview.qualities.as_slice() {
        qualities.push(Quality { label: labelled("Best", [name(best), size(best)]), kind: Kind::Best });
        qualities.extend(others.iter().filter_map(|quality| {
            let label = labelled(&name(quality)?, [size(quality), None]);
            Some(Quality { label, kind: Kind::UpTo(quality.height) })
        }));
    }
    qualities.extend(sound(preview.audio_size));
    qualities
}

fn usual() -> Vec<Quality> {
    let best = Quality { label: "Best".into(), kind: Kind::Best };
    let heights =
        HEIGHTS.map(|height| Quality { label: format!("Up to {height}p"), kind: Kind::UpTo(height) });
    [best].into_iter().chain(heights).chain(sound(None)).collect()
}

/// The one that comes closest to what the settings say.
fn preferred(qualities: &[Quality], settings: &MediaSettings) -> usize {
    let wanted = match settings.format {
        MediaFormat::Audio => Kind::Sound,
        MediaFormat::Mp3 => Kind::Mp3,
        MediaFormat::Best | MediaFormat::Compatible => match settings.max_height {
            None => Kind::Best,
            Some(highest) => {
                let heights = qualities.iter().filter_map(|quality| match quality.kind {
                    Kind::UpTo(height) => Some(height),
                    _ => None,
                });
                let (fitting, larger): (Vec<_>, Vec<_>) = heights.partition(|height| *height <= highest);
                // If all of them are larger, the smallest one is meant.
                fitting.into_iter().max().or(larger.into_iter().min()).map_or(Kind::Best, Kind::UpTo)
            }
        },
    };
    qualities.iter().position(|quality| quality.kind == wanted).unwrap_or(0)
}

/// If the best one of a page is within the limit of the settings, it is meant.
fn preferred_of(preview: &MediaPreview, qualities: &[Quality], settings: &MediaSettings) -> usize {
    let best = preview.qualities.first().map_or(0, |best| best.height);
    if settings.format.has_picture() && settings.max_height.is_some_and(|highest| best <= highest) {
        return 0;
    }
    preferred(qualities, settings)
}

/// Such as "1080p" or "Sound only", for a short summary.
pub fn list_name(settings: &MediaSettings) -> String {
    let qualities = usual();
    qualities[preferred(&qualities, settings)].label.clone()
}

/// A choice between the qualities, and whether it has to play everywhere.
pub struct QualityRows {
    pub quality: adw::ComboRow,
    pub plays_everywhere: adw::SwitchRow,
    qualities: RefCell<Vec<Quality>>,
    loading: Cell<bool>,
    changed: RefCell<Option<Box<dyn Fn()>>>,
}

impl QualityRows {
    pub fn new(title: &str) -> Rc<Self> {
        // In the subtitle there is room for all of it.
        let quality = adw::ComboRow::builder().title(title).use_subtitle(true).build();
        let plays_everywhere = adw::SwitchRow::builder()
            .title("Plays Everywhere (MP4)")
            .subtitle("Also on televisions and old devices, sometimes with a lower quality")
            .build();
        let rows = Rc::new(Self {
            quality,
            plays_everywhere,
            qualities: RefCell::default(),
            loading: Cell::default(),
            changed: RefCell::default(),
        });
        rows.quality.connect_selected_notify(glib::clone!(
            #[weak]
            rows,
            move |_| {
                rows.plays_everywhere.set_sensitive(rows.has_picture());
                rows.report();
            }
        ));
        rows.plays_everywhere.connect_active_notify(glib::clone!(
            #[weak]
            rows,
            move |_| rows.report()
        ));
        rows
    }

    pub fn connect_changed(&self, changed: impl Fn() + 'static) {
        self.changed.replace(Some(Box::new(changed)));
    }

    fn report(&self) {
        if let Some(changed) = self.changed.borrow().as_ref().filter(|_| !self.loading.get()) {
            changed();
        }
    }

    /// For any page, starting with what the settings say.
    pub fn show_usual(&self, settings: &MediaSettings) {
        let qualities = usual();
        let selected = preferred(&qualities, settings);
        self.show(qualities, selected, settings);
    }

    pub fn show_offered(&self, preview: &MediaPreview, settings: &MediaSettings) {
        // Each video of a playlist has qualities of its own.
        if !preview.entries.is_empty() {
            return self.show_usual(settings);
        }
        let qualities = offered(preview);
        let selected = preferred_of(preview, &qualities, settings);
        self.show(qualities, selected, settings);
    }

    fn show(&self, qualities: Vec<Quality>, selected: usize, settings: &MediaSettings) {
        self.loading.set(true);
        if *self.qualities.borrow() != qualities {
            let labels: Vec<&str> = qualities.iter().map(|quality| quality.label.as_str()).collect();
            self.quality.set_model(Some(&gtk::StringList::new(&labels)));
            self.qualities.replace(qualities);
        }
        self.quality.set_selected(selected as u32);
        // Only a choice of the picture says something about it.
        if settings.format.has_picture() {
            self.plays_everywhere.set_active(settings.format == MediaFormat::Compatible);
        }
        self.plays_everywhere.set_sensitive(self.has_picture());
        self.loading.set(false);
    }

    fn kind(&self) -> Kind {
        let qualities = self.qualities.borrow();
        qualities.get(self.quality.selected() as usize).map_or(Kind::Best, |quality| quality.kind)
    }

    fn has_picture(&self) -> bool {
        matches!(self.kind(), Kind::Best | Kind::UpTo(_))
    }

    /// Without subtitles.
    pub fn request(&self) -> MediaRequest {
        let picture = match self.plays_everywhere.is_active() {
            true => MediaFormat::Compatible,
            false => MediaFormat::Best,
        };
        let (format, max_height) = match self.kind() {
            Kind::Best => (picture, None),
            Kind::UpTo(height) => (picture, Some(height)),
            Kind::Sound => (MediaFormat::Audio, None),
            Kind::Mp3 => (MediaFormat::Mp3, None),
        };
        MediaRequest { format, max_height, ..MediaRequest::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(heights: &[u32]) -> MediaPreview {
        let quality = |&height: &u32| MediaQuality {
            height,
            fps: if height > 720 { 60 } else { 30 },
            is_hdr: height > 1440,
            size: Some(u64::from(height) * 1_000_000),
        };
        MediaPreview {
            qualities: heights.iter().map(quality).collect(),
            audio_size: Some(10_000_000),
            ..MediaPreview::default()
        }
    }

    fn labels(preview: &MediaPreview) -> Vec<String> {
        offered(preview).into_iter().map(|quality| quality.label).collect()
    }

    #[test]
    fn qualities_say_what_they_cost() {
        assert_eq!(
            labels(&preview(&[2160, 1080, 720])),
            [
                "Best · 2160p60 HDR · 2.2 GB",
                "1080p60 · 1.1 GB",
                "720p · 720.0 MB",
                "Sound only · 10.0 MB",
                "Sound only as MP3"
            ]
        );
    }

    #[test]
    fn a_site_may_tell_little() {
        assert_eq!(labels(&preview(&[]))[0], "Sound only · 10.0 MB");
        let mut unknown = preview(&[0]);
        unknown.qualities[0].size = None;
        assert_eq!(labels(&unknown)[0], "Best");
    }

    #[test]
    fn the_settings_decide_what_comes_first() {
        let chosen = |heights: &[u32], format, max_height| {
            let settings = MediaSettings { format, max_height, ..MediaSettings::default() };
            let preview = preview(heights);
            let qualities = offered(&preview);
            qualities[preferred_of(&preview, &qualities, &settings)].kind
        };
        let best = MediaFormat::Best;
        assert_eq!(chosen(&[2160, 1080, 720], best, None), Kind::Best);
        assert_eq!(chosen(&[2160, 1080, 720], best, Some(1080)), Kind::UpTo(1080));
        assert_eq!(chosen(&[2160, 1440, 720], best, Some(1080)), Kind::UpTo(720));
        // The best one that there is fits.
        assert_eq!(chosen(&[720, 360], best, Some(1080)), Kind::Best);
        assert_eq!(chosen(&[2160, 1440], best, Some(480)), Kind::UpTo(1440));
        assert_eq!(chosen(&[1080], MediaFormat::Mp3, Some(720)), Kind::Mp3);
        assert_eq!(chosen(&[], best, None), Kind::Sound);
    }

    #[test]
    fn a_list_of_many_has_the_usual_ones() {
        let settings = |format, max_height| MediaSettings { format, max_height, ..MediaSettings::default() };
        assert_eq!(list_name(&settings(MediaFormat::Best, Some(1080))), "Up to 1080p");
        assert_eq!(list_name(&settings(MediaFormat::Compatible, None)), "Best");
        assert_eq!(list_name(&settings(MediaFormat::Audio, None)), "Sound only");
        assert_eq!(list_name(&settings(MediaFormat::Best, Some(1200))), "Up to 1080p");
    }
}
