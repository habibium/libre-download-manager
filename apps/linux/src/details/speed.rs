use adw::prelude::*;
use ldm_ipc::types::{DownloadDetails, DownloadInfo, DownloadState, format};

use crate::chart::{Chart, KeyFigure, SpeedFigure};
use crate::widgets::{Stat, card, wrapping};

pub struct SpeedSection {
    pub root: adw::PreferencesGroup,
    now: Stat,
    receiving: Stat,
    sending: Stat,
    average: Stat,
    highest: Stat,
    chart: Chart,
}

impl Default for SpeedSection {
    fn default() -> Self {
        let now = Stat::new("Now", None);
        let receiving = Stat::new("Receiving", Some(KeyFigure::Received));
        let sending = Stat::new("Sending", Some(KeyFigure::Sent));
        let average = Stat::new("Average", None);
        let highest = Stat::new("Highest", None);
        let stats =
            wrapping([&now, &receiving, &sending, &average, &highest].map(|stat| stat.root.clone()), 30);
        let chart = Chart::default();
        let root = adw::PreferencesGroup::builder().title("Speed").build();
        root.add(&card(&[stats.upcast_ref(), chart.upcast_ref()]));
        Self { root, now, receiving, sending, average, highest, chart }
    }
}

impl SpeedSection {
    /// `limit_of_all` is that of the settings.
    pub fn show(&self, info: &DownloadInfo, details: &DownloadDetails, limit_of_all: u64) {
        let has_run = details.speed_history.iter().chain(&details.upload_history).any(|&speed| speed > 0);
        self.root.set_visible(has_run);
        if !has_run {
            return;
        }
        let is_live = info.connections > 0
            || info.speed > 0
            || info.upload_speed > 0
            || matches!(info.state, DownloadState::Downloading | DownloadState::Seeding);
        let sends = details.upload_history.iter().any(|&speed| speed > 0);
        let [now, receiving, sending] = current(info, sends, is_live).map(|speed| speed.map(format::speed));
        self.now.set(now.as_deref());
        self.receiving.set(receiving.as_deref());
        self.sending.set(sending.as_deref());
        self.average.set(Some(&format::speed(details.average_speed)));
        self.highest.set(Some(&format::speed(details.peak_speed)));
        let limits = [info.speed_limit, limit_of_all];
        self.chart.show(SpeedFigure {
            received: details.speed_history.clone(),
            sent: details.upload_history.clone(),
            limit: limits.into_iter().filter(|&limit| limit > 0).min().filter(|_| is_live).unwrap_or(0),
            average: Some(details.average_speed),
            is_live,
            is_compact: false,
        });
    }
}

/// Values for "Now", "Receiving" and "Sending". One direction needs no name, unless it is sending.
fn current(info: &DownloadInfo, sends: bool, is_live: bool) -> [Option<u64>; 3] {
    let is_complete = info.state == DownloadState::Seeding;
    [
        (is_live && !sends && !is_complete).then_some(info.speed),
        (is_live && sends && !is_complete).then_some(info.speed),
        (is_live && (sends || is_complete)).then_some(info.upload_speed),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::info;

    #[test]
    fn only_directions_that_matter_are_named() {
        let with = |state| DownloadInfo { speed: 5, upload_speed: 2, ..info(1, state) };
        let downloading = with(DownloadState::Downloading);
        assert_eq!(current(&downloading, false, true), [Some(5), None, None]);
        assert_eq!(current(&downloading, true, true), [None, Some(5), Some(2)]);
        // What the last seconds of the download have left behind is of no interest.
        assert_eq!(current(&with(DownloadState::Seeding), false, true), [None, None, Some(2)]);
        assert_eq!(current(&with(DownloadState::Paused), true, false), [None, None, None]);
    }
}
