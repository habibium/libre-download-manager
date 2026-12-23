//! The speed of everything at the top of the list, with a small graph of the last minute.

use gtk::prelude::*;
use ldm_ipc::types::{DownloadInfo, DownloadState, Stats, format};

use crate::chart::{Chart, SpeedFigure};
use crate::widgets::set_text;

/// What there is to do, as far as the list knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Queue {
    pub running: usize,
    pub waiting: usize,
    pub seeding: usize,
    /// Bytes that running and waiting downloads still lack.
    pub needed: u64,
    /// At least one of them does not know its size.
    pub is_uncertain: bool,
    /// Of all downloads together; `0` means unlimited.
    pub speed_limit: u64,
}

impl Queue {
    pub fn of<'a>(downloads: impl IntoIterator<Item = &'a DownloadInfo>) -> Self {
        let mut queue = Self::default();
        for info in downloads {
            match info.state {
                DownloadState::Seeding => queue.seeding += 1,
                DownloadState::Queued => queue.waiting += 1,
                state if state.is_active() => queue.running += 1,
                _ => continue,
            }
            if info.state == DownloadState::Seeding {
                continue;
            }
            match info.total {
                Some(total) => queue.needed += total.saturating_sub(info.downloaded),
                None => queue.is_uncertain = true,
            }
        }
        queue
    }

    pub fn is_busy(&self) -> bool {
        self.running + self.seeding > 0
    }

    /// "3 running, 2 waiting · 4 min left"
    fn summary(&self, speed: u64) -> String {
        let counts = [(self.running, "running"), (self.waiting, "waiting"), (self.seeding, "seeding")];
        let counts: Vec<String> = counts
            .iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, name)| format!("{count} {name}"))
            .collect();
        let mut summary = counts.join(", ");
        if let Some(seconds) =
            self.needed.checked_div(speed).filter(|_| !self.is_uncertain && self.needed > 0)
        {
            summary.push_str(&format!(" · {} left", format::duration(seconds.max(1))));
        }
        summary
    }
}

/// Opens the statistics.
pub struct TotalSpeed {
    pub root: gtk::Button,
    speed: gtk::Label,
    summary: gtk::Label,
    chart: Chart,
}

impl Default for TotalSpeed {
    fn default() -> Self {
        let speed = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["title-4", "numeric"])
            .build();
        let summary = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["caption", "dimmed", "numeric"])
            .build();
        let text = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .hexpand(true)
            .build();
        text.append(&speed);
        text.append(&summary);
        let chart = Chart::default();
        chart.set_hexpand(true);
        chart.set_valign(gtk::Align::Center);
        chart.set_can_target(false);
        // The button has a text that says it all.
        chart.set_accessible_role(gtk::AccessibleRole::Presentation);
        let content = gtk::Box::builder().spacing(18).homogeneous(true).build();
        content.append(&text);
        content.append(&chart);
        let root = gtk::Button::builder()
            .child(&content)
            .action_name("win.statistics")
            .css_classes(["card", "activatable", "total-speed"])
            .build();
        Self { root, speed, summary, chart }
    }
}

impl TotalSpeed {
    pub fn show(&self, stats: &Stats, queue: &Queue) {
        let speed = match (queue.running, stats.upload_speed) {
            (0, sent) if queue.seeding > 0 => format!("{} sent", format::speed(sent)),
            (_, _) => format::speed(stats.speed),
        };
        let summary = queue.summary(stats.speed);
        set_text(&self.speed, &speed);
        set_text(&self.summary, &summary);
        self.chart.show(SpeedFigure {
            received: last_minute(&stats.speed_history),
            sent: last_minute(&stats.upload_history),
            is_live: true,
            is_compact: true,
            ..SpeedFigure::default()
        });
        let sent = match stats.upload_speed {
            0 => String::new(),
            sent => format!(", {} sent", format::speed(sent)),
        };
        let details = format!("{} received{sent}, {summary}", format::speed(stats.speed));
        self.root.set_tooltip_text(Some(&format!("{details}\nShow Statistics")));
        self.root.update_property(&[gtk::accessible::Property::Label(&format!("All downloads: {details}"))]);
    }
}

fn last_minute(history: &[u64]) -> Vec<u64> {
    history[history.len().saturating_sub(SpeedFigure::COMPACT_SECONDS)..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::info;

    fn with(id: u64, state: DownloadState, total: Option<u64>) -> DownloadInfo {
        DownloadInfo { total, downloaded: 100, ..info(id, state) }
    }

    #[test]
    fn only_what_runs_or_waits_counts() {
        let downloads = [
            with(1, DownloadState::Downloading, Some(1100)),
            with(2, DownloadState::Queued, Some(600)),
            with(3, DownloadState::Paused, Some(9000)),
            with(4, DownloadState::Failed, None),
            with(5, DownloadState::Seeding, Some(100)),
        ];
        let queue = Queue::of(&downloads);
        assert_eq!((queue.running, queue.waiting, queue.seeding), (1, 1, 1));
        assert_eq!((queue.needed, queue.is_uncertain), (1500, false));
        assert_eq!(queue.summary(100), "1 running, 1 waiting, 1 seeding · 15 s left");
        assert_eq!(queue.summary(0), "1 running, 1 waiting, 1 seeding");
        assert!(queue.is_busy());
        assert!(!Queue::of(&downloads[2..4]).is_busy());
    }

    #[test]
    fn there_is_no_guess_without_a_size() {
        let queue = Queue::of(&[with(1, DownloadState::Downloading, None)]);
        assert_eq!(queue.summary(100), "1 running");
    }
}
