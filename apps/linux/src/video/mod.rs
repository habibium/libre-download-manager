//! Videos of web pages: what a page offers, in which quality, and the programs that fetch it.

mod language;
mod picture;
mod programs;
mod quality;
mod section;

use ldm_ipc::types::MediaPreview;

pub use language::{LANGUAGES, language_name};
pub use programs::{Programs, ProgramsCard, Standing, listed};
pub use quality::QualityRows;
pub use section::{Stage, VideoSection};

/// "10:35", "1:02:03"
pub fn length(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// "10:35 · Blender · YouTube"
fn facts(preview: &MediaPreview) -> String {
    let count = preview.entries.len();
    let length = match (count, preview.duration) {
        (1, _) => "1 video".into(),
        (2.., _) => format!("{count} videos"),
        _ if preview.is_live => "Live".into(),
        (_, Some(seconds)) if seconds > 0 => length(seconds),
        _ => String::new(),
    };
    let parts = [length.as_str(), &preview.author, &preview.site];
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_look_as_in_players() {
        assert_eq!([0, 59, 635, 3723, 36_000].map(length).join(" "), "0:00 0:59 10:35 1:02:03 10:00:00");
    }

    #[test]
    fn facts_leave_out_what_is_unknown() {
        let mut preview = MediaPreview {
            author: "Blender".into(),
            site: "YouTube".into(),
            duration: Some(635),
            ..MediaPreview::default()
        };
        assert_eq!(facts(&preview), "10:35 · Blender · YouTube");
        preview.is_live = true;
        assert_eq!(facts(&preview), "Live · Blender · YouTube");
        preview.entries = vec![Default::default(); 24];
        preview.author.clear();
        assert_eq!(facts(&preview), "24 videos · YouTube");
        assert_eq!(facts(&MediaPreview::default()), "");
    }
}
