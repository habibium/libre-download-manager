//! One bar for picture and sound, which arrive one after the other.

use ldm_engine::MediaProgress;
use serde::Deserialize;

/// Below this change, a new estimate is not worth a jump.
const STEADY: f64 = 0.02;
/// No video is that large, whatever a page says, and sums stay within bounds.
pub const MOST: f64 = 1e15;
/// So many files of a stream tell more about its length than its bit rate.
const TELLING: u64 = 3;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Report {
    pub status: String,
    pub downloaded_bytes: Option<f64>,
    pub total_bytes: Option<f64>,
    pub total_bytes_estimate: Option<f64>,
    pub fragment_index: Option<f64>,
    pub fragment_count: Option<f64>,
}

#[derive(Debug, Default)]
struct Part {
    id: String,
    expected: Option<u64>,
    downloaded: u64,
    /// When the last file of the stream was complete.
    at_boundary: (u64, u64),
    total: Option<u64>,
    is_finished: bool,
    /// Has reported in this run of yt-dlp.
    is_known: bool,
}

#[derive(Debug, Default)]
pub struct Progress {
    parts: Vec<Part>,
    received: u64,
    shown_total: Option<u64>,
    /// Of the total. Never goes back.
    fraction: f64,
    downloaded: u64,
    /// What [`Self::measure`] has seen.
    measured: u64,
}

impl Progress {
    /// Before each run. What is there stays, if the formats are the same.
    pub fn expect(&mut self, parts: Vec<(String, Option<u64>)>) {
        let is_same = parts.iter().map(|(id, _)| id).eq(self.parts.iter().map(|part| &part.id));
        if is_same {
            self.parts.iter_mut().for_each(|part| part.is_known = false);
            return;
        }
        let part = |(id, expected)| Part { id, expected, ..Part::default() };
        *self = Self {
            parts: parts.into_iter().map(part).collect(),
            received: self.received,
            measured: self.measured,
            ..Self::default()
        };
    }

    pub fn update(&mut self, id: &str, report: &Report) {
        let is_finished = report.status == "finished";
        // Subtitles, for example.
        let Some(part) = self.parts.iter_mut().find(|part| part.id == id) else { return };
        let bytes = |value: Option<f64>| value.filter(|value| (0.0..=MOST).contains(value)).map(|v| v as u64);
        let downloaded =
            bytes(report.downloaded_bytes).or(bytes(report.total_bytes)).unwrap_or(part.downloaded);
        // The first report counts what was there before.
        let is_new = part.is_known || (is_finished && report.downloaded_bytes.is_some());
        if is_new {
            self.received += downloaded.saturating_sub(part.downloaded);
        }
        part.is_known = true;
        part.downloaded = downloaded;
        part.is_finished = is_finished;
        part.total = bytes(report.total_bytes).or(part.total);
        if let (Some(index), Some(count)) = (bytes(report.fragment_index), bytes(report.fragment_count))
            && index > 0
            && index != part.at_boundary.0
        {
            part.at_boundary = (index, downloaded);
            if index >= TELLING && count >= index {
                part.expected = Some((downloaded as f64 / index as f64 * count as f64).min(MOST) as u64);
            }
        }
        if part.expected.is_none() {
            part.expected = bytes(report.total_bytes_estimate).filter(|_| part.at_boundary.0 > 0);
        }
        self.renew();
    }

    /// What is in the folder before a run.
    pub fn begin_with(&mut self, length: u64) {
        self.measured = length;
    }

    /// For what reports nothing: the length of its files so far.
    pub fn measure(&mut self, length: u64) {
        self.received += length.saturating_sub(self.measured);
        self.measured = self.measured.max(length);
        self.downloaded = self.downloaded.max(length);
    }

    pub fn has_reports(&self) -> bool {
        self.parts.iter().any(|part| part.is_known)
    }

    fn renew(&mut self) {
        let downloaded: u64 = self.parts.iter().map(|part| part.downloaded).sum();
        // The picture comes first. Next to it, sound of an unknown length hardly matters.
        let is_known = self.parts.first().is_some_and(|picture| picture.total().is_some());
        let total: u64 = self.parts.iter().map(|part| part.total().unwrap_or(part.downloaded)).sum();
        let Some(total) = Some(total).filter(|total| is_known && *total > 0) else {
            self.downloaded = self.downloaded.max(downloaded);
            return;
        };
        let total = match self.shown_total {
            Some(shown) if shown.abs_diff(total) as f64 <= shown as f64 * STEADY && shown >= downloaded => {
                shown
            }
            _ => total,
        };
        let fraction = (downloaded as f64 / total as f64).min(1.0);
        self.fraction = self.fraction.max(fraction);
        self.shown_total = Some(total);
        self.downloaded = (total as f64 * self.fraction) as u64;
    }

    pub fn shown(&self, connections: u32) -> MediaProgress {
        MediaProgress {
            received: self.received,
            downloaded: self.downloaded,
            total: self.shown_total,
            connections,
        }
    }
}

impl Part {
    fn total(&self) -> Option<u64> {
        if self.is_finished {
            return Some(self.downloaded);
        }
        self.total.or(self.expected).map(|total| total.max(self.downloaded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loading(downloaded: u64, total: Option<u64>) -> Report {
        Report {
            status: "downloading".into(),
            downloaded_bytes: Some(downloaded as f64),
            total_bytes: total.map(|total| total as f64),
            ..Report::default()
        }
    }

    fn finished(total: u64) -> Report {
        Report { status: "finished".into(), ..loading(total, Some(total)) }
    }

    fn fraction(progress: &Progress) -> f64 {
        let shown = progress.shown(1);
        shown.downloaded as f64 / shown.total.unwrap() as f64
    }

    #[test]
    fn picture_and_sound_in_one() {
        let mut progress = Progress::default();
        progress.expect(vec![("v".into(), Some(9000)), ("a".into(), Some(1000))]);
        progress.update("v", &loading(10, Some(9000)));
        progress.update("v", &loading(4500, Some(9000)));
        assert_eq!(
            progress.shown(2),
            MediaProgress { received: 4490, downloaded: 4500, total: Some(10_000), connections: 2 }
        );
        progress.update("v", &finished(9000));
        assert_eq!(progress.shown(1).downloaded, 9000);
        progress.update("a", &finished(1000));
        let shown = progress.shown(1);
        assert_eq!((shown.downloaded, shown.total, shown.received), (10_000, Some(10_000), 9990));
    }

    #[test]
    fn never_backwards() {
        let mut progress = Progress::default();
        progress.expect(vec![("v".into(), Some(1000)), ("a".into(), None)]);
        let mut last = 0.0;
        let mut bytes = 0;
        // The files grow, so every estimate is too low.
        for index in 0..40u64 {
            bytes += 100 + index * 30;
            let report = Report {
                fragment_index: Some(index as f64),
                fragment_count: Some(40.0),
                ..loading(bytes, None)
            };
            progress.update("v", &report);
            if progress.shown_total.is_some() {
                assert!(fraction(&progress) >= last - 0.001, "{index}: {} after {last}", fraction(&progress));
                last = fraction(&progress);
            }
        }
        progress.update("v", &finished(bytes));
        progress.update("a", &loading(1, Some(500_000)));
        assert!(last == 0.0 || fraction(&progress) >= last - 0.001);
    }

    #[test]
    fn going_on_counts_only_what_is_new() {
        let parts = || vec![("v".to_owned(), Some(9000)), ("a".to_owned(), Some(1000))];
        let mut progress = Progress::default();
        progress.expect(parts());
        // Half of it was there already.
        progress.update("v", &loading(4500, Some(9000)));
        progress.update("v", &loading(5000, Some(9000)));
        assert_eq!((progress.shown(1).received, progress.shown(1).downloaded), (500, 5000));
        // Another run, for a new limit.
        progress.expect(parts());
        progress.update("v", &loading(5000, Some(9000)));
        progress.update("v", &loading(6000, Some(9000)));
        assert_eq!((progress.shown(1).received, progress.shown(1).downloaded), (1500, 6000));
        // yt-dlp says no more than the size of a part that is complete.
        progress.expect(parts());
        progress.update(
            "v",
            &Report { status: "finished".into(), total_bytes: Some(9000.0), ..Report::default() },
        );
        assert_eq!((progress.shown(1).received, progress.shown(1).downloaded), (1500, 9000));
        // The server starts over, which nobody has to see.
        progress.update("a", &loading(800, Some(1000)));
        progress.update("a", &loading(10, Some(1000)));
        assert_eq!(progress.shown(1).downloaded, 9800);
    }

    #[test]
    fn sound_of_unknown_length() {
        let mut progress = Progress::default();
        progress.expect(vec![("v".into(), Some(1000)), ("a".into(), None)]);
        progress.update("v", &loading(500, None));
        assert_eq!((progress.shown(1).downloaded, progress.shown(1).total), (500, Some(1000)));
        let mut progress = Progress::default();
        progress.expect(vec![("v".into(), None), ("a".into(), Some(100))]);
        progress.update("a", &loading(50, None));
        assert_eq!(progress.shown(1).total, None);
    }

    #[test]
    fn another_choice_starts_over() {
        let mut progress = Progress::default();
        progress.expect(vec![("v".into(), Some(100))]);
        progress.update("v", &finished(100));
        progress.expect(vec![("w".into(), Some(400))]);
        assert_eq!((progress.shown(1).downloaded, progress.shown(1).received), (0, 100));
    }

    #[test]
    fn what_reports_nothing() {
        let mut progress = Progress::default();
        progress.begin_with(1000);
        progress.expect(vec![("live".into(), None)]);
        progress.measure(1500);
        progress.measure(1200);
        progress.measure(1700);
        assert_eq!((progress.shown(1).received, progress.shown(1).downloaded), (700, 1700));
    }

    #[test]
    fn what_nobody_expects() {
        let mut progress = Progress::default();
        progress.expect(vec![("v".into(), None)]);
        progress.update("subtitles", &finished(100));
        assert_eq!(progress.shown(1), MediaProgress { connections: 1, ..MediaProgress::default() });
        progress.update("v", &loading(5, None));
        progress.update("v", &loading(7, None));
        assert_eq!((progress.shown(1).downloaded, progress.shown(1).total), (7, None));
        progress.update(
            "v",
            &Report { downloaded_bytes: Some(-5.0), total_bytes: Some(f64::NAN), ..Report::default() },
        );
        assert_eq!(progress.shown(1).downloaded, 7);
        for id in ["v", "a"] {
            progress.expect(vec![("v".into(), None), ("a".into(), None)]);
            let absurd =
                Report { downloaded_bytes: Some(1e300), total_bytes: Some(1e300), ..Report::default() };
            progress.update(id, &absurd);
        }
        assert_eq!(progress.shown(1).total, None);
    }
}
