//! Human-readable sizes, speeds and durations. Decimal units, like GNOME and most browsers.

use crate::{DisplayText, DownloadState};

const UNITS: [&str; 6] = ["B", "kB", "MB", "GB", "TB", "PB"];

pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = 0;
    // 999.95 would round up to "1000.0", so switch units just before that.
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 { format!("{bytes} B") } else { format!("{value:.1} {}", UNITS[unit]) }
}

pub fn speed(bytes_per_second: u64) -> String {
    format!("{}/s", size(bytes_per_second))
}

pub fn duration(seconds: u64) -> String {
    let (days, hours) = (seconds / 86_400, seconds / 3600 % 24);
    let (minutes, secs) = (seconds / 60 % 60, seconds % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{secs} s"),
        (0, 0, _) if minutes >= 10 || secs == 0 => format!("{minutes} min"),
        (0, 0, _) => format!("{minutes} min {secs} s"),
        (0, _, 0) => format!("{hours} h"),
        (0, _, _) => format!("{hours} h {minutes} min"),
        (_, 0, _) => format!("{days} d"),
        _ => format!("{days} d {hours} h"),
    }
}

/// Parses "500k", "1.5M", "2 MB/s" or a plain byte count. `0` and "unlimited" mean no limit.
pub fn parse_speed(text: &str) -> Option<u64> {
    let text = text.trim().to_ascii_lowercase();
    if matches!(text.as_str(), "unlimited" | "none" | "off") {
        return Some(0);
    }
    let text = text.strip_suffix("/s").unwrap_or(&text).trim_end();
    let digits = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    let factor = match unit.trim() {
        "" | "b" => 1.0,
        "k" | "kb" => 1e3,
        "m" | "mb" => 1e6,
        "g" | "gb" => 1e9,
        "ki" | "kib" => 1024.0,
        "mi" | "mib" => 1024.0 * 1024.0,
        "gi" | "gib" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let value = number.parse::<f64>().ok()? * factor;
    (value.is_finite() && value >= 0.0 && value < u64::MAX as f64).then_some(value.round() as u64)
}

pub struct TextInput<'a> {
    pub state: DownloadState,
    pub total: Option<u64>,
    pub downloaded: u64,
    pub speed: u64,
    pub eta_seconds: Option<u64>,
    pub error: Option<&'a str>,
    pub uploaded: u64,
    pub upload_speed: u64,
    /// Says more than the word for the state, while it is queued, connecting or being processed: "Starts
    /// at 02:00", "Joining picture and sound". After the end, it goes with the size: "Not unpacked: the
    /// archive needs a password".
    pub note: Option<&'a str>,
}

pub fn display_text(input: &TextInput<'_>) -> DisplayText {
    use DownloadState::*;

    let status = match (input.state, input.error) {
        (Queued | Connecting | Processing, _) if input.note.is_some() => {
            input.note.unwrap_or_default().to_owned()
        }
        (Queued, _) => "Queued".to_owned(),
        (Connecting, _) => "Connecting…".to_owned(),
        (Downloading, _) => "Downloading".to_owned(),
        (Retrying, Some(error)) => format!("Retrying: {error}"),
        (Retrying, None) => "Retrying".to_owned(),
        (Checking, _) => "Checking".to_owned(),
        (Processing, _) => "Processing".to_owned(),
        (Paused, Some(error)) => format!("Paused: {error}"),
        (Paused, None) => "Paused".to_owned(),
        (Seeding, _) => "Seeding".to_owned(),
        (Completed, _) => "Completed".to_owned(),
        (Failed, Some(error)) => format!("Failed: {error}"),
        (Failed, None) => "Failed".to_owned(),
        (Cancelled, _) => "Cancelled".to_owned(),
    };

    let size = match input.total {
        _ if input.state.has_file() => size(input.downloaded),
        Some(total) => format!("{} of {}", size(input.downloaded), size(total)),
        None if input.downloaded > 0 => size(input.downloaded),
        None => String::new(),
    };

    let transferring = input.state == Downloading;
    let speed = if transferring { speed(input.speed) } else { String::new() };
    let eta = match input.eta_seconds {
        Some(seconds) if transferring => format!("{} left", duration(seconds)),
        _ => String::new(),
    };

    let upload = if input.upload_speed > 0 { self::speed(input.upload_speed) } else { String::new() };
    let sent =
        if input.state == Seeding { format!("{} sent", self::size(input.uploaded)) } else { String::new() };

    let parts: &[&str] = match input.state {
        Downloading => &[&size, &speed, &eta],
        Completed => &[&size, input.note.unwrap_or_default()],
        Seeding => &[&status, &size, &sent, &upload],
        Cancelled => &[&status],
        _ => &[&status, &size],
    };
    let summary = parts.iter().copied().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");

    DisplayText { status, size, speed, eta, upload, summary }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1000), "1.0 kB");
        assert_eq!(size(999_949), "999.9 kB");
        assert_eq!(size(999_950), "1.0 MB");
        assert_eq!(size(1_500_000_000), "1.5 GB");
        assert_eq!(size(u64::MAX), "18446.7 PB");
    }

    #[test]
    fn durations() {
        assert_eq!(duration(0), "0 s");
        assert_eq!(duration(59), "59 s");
        assert_eq!(duration(130), "2 min 10 s");
        assert_eq!(duration(660), "11 min");
        assert_eq!(duration(3_600), "1 h");
        assert_eq!(duration(5_400), "1 h 30 min");
        assert_eq!(duration(100_000), "1 d 3 h");
    }

    #[test]
    fn speeds_parse() {
        assert_eq!(parse_speed("500k"), Some(500_000));
        assert_eq!(parse_speed("1.5 MB/s"), Some(1_500_000));
        assert_eq!(parse_speed("1MiB"), Some(1_048_576));
        assert_eq!(parse_speed("4096"), Some(4096));
        assert_eq!(parse_speed("unlimited"), Some(0));
        assert_eq!(parse_speed(""), None);
        assert_eq!(parse_speed("fast"), None);
        assert_eq!(parse_speed("-5k"), None);
        assert_eq!(parse_speed("1.2.3k"), None);
    }

    #[test]
    fn summary_shows_what_matters() {
        let mut input = TextInput {
            state: DownloadState::Downloading,
            total: Some(100_000_000),
            downloaded: 25_000_000,
            speed: 5_000_000,
            eta_seconds: Some(15),
            error: None,
            uploaded: 0,
            upload_speed: 0,
            note: None,
        };
        assert_eq!(display_text(&input).summary, "25.0 MB of 100.0 MB · 5.0 MB/s · 15 s left");
        input.state = DownloadState::Failed;
        input.error = Some("server returned 404 Not Found");
        assert_eq!(
            display_text(&input).summary,
            "Failed: server returned 404 Not Found · 25.0 MB of 100.0 MB"
        );
        input.state = DownloadState::Seeding;
        (input.downloaded, input.uploaded, input.upload_speed) = (100_000_000, 40_000_000, 250_000);
        assert_eq!(display_text(&input).summary, "Seeding · 100.0 MB · 40.0 MB sent · 250.0 kB/s");
        (input.state, input.note) = (DownloadState::Processing, Some("Joining picture and sound"));
        assert_eq!(display_text(&input).summary, "Joining picture and sound · 100.0 MB of 100.0 MB");
        (input.state, input.note) = (DownloadState::Completed, Some("Not unpacked: the archive is damaged"));
        assert_eq!(display_text(&input).summary, "100.0 MB · Not unpacked: the archive is damaged");
    }
}
