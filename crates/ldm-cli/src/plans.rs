//! What holds for all downloads right now, in sentences, and the commands that change it.

use std::io::Write;

use ldm_ipc::protocol::*;
use ldm_ipc::types::{
    DownloadInfo, DownloadState, EngineStatus, Settings, SettingsPatch, Snapshot, WhenDone, format,
};
use ldm_ipc::{Error as IpcError, Notification};

use crate::{Error, calendar, connect, print_json};

/// Everything at once. The status is in no other answer.
pub fn snapshot() -> Result<Snapshot, Error> {
    let mut events = connect()?.subscribe()?;
    loop {
        match events.wait()? {
            Notification::Snapshot(snapshot) => return Ok(snapshot),
            Notification::Shutdown => return Err(IpcError::Disconnected.into()),
            Notification::Event(_) => {}
        }
    }
}

/// Only while something waits for it.
pub fn waiting(status: &EngineStatus, downloads: &[DownloadInfo], now: u64) -> Option<String> {
    let until = status.waits_until?;
    let waits = |info: &DownloadInfo| info.state == DownloadState::Queued;
    downloads.iter().any(waits).then(|| format!("Downloads wait until {}", calendar::soon(until, now)))
}

/// Only while it slows something down.
pub fn slow(status: &EngineStatus, settings: &Settings, downloads: &[DownloadInfo]) -> Option<String> {
    let runs = |info: &DownloadInfo| info.state.is_active() || info.state == DownloadState::Seeding;
    let is_felt = status.is_slow && downloads.iter().any(runs);
    is_felt.then(|| format!("Slow mode is on: {} at most", format::speed(settings.slow_limit)))
}

pub fn when_done(status: &EngineStatus, now: u64) -> Option<String> {
    let (soon, later) = match status.when_done {
        WhenDone::Nothing => return None,
        WhenDone::Sleep => ("Goes to sleep", "the computer goes to sleep"),
        WhenDone::ShutDown => ("Shuts down", "the computer shuts down"),
    };
    Some(match status.when_done_at {
        Some(at) => match at.saturating_sub(now) {
            0 => format!("{soon} now"),
            1 => format!("{soon} in 1 second"),
            seconds => format!("{soon} in {seconds} seconds"),
        },
        None => format!("When everything is done, {later}"),
    })
}

/// Below the list.
pub fn notes(snapshot: &Snapshot, now: u64) -> Vec<String> {
    let Snapshot { downloads, settings, status } = snapshot;
    let waiting =
        waiting(status, downloads, now).map(|text| format!("{text}. 'ldm start <id> --now' does not wait"));
    let slow = slow(status, settings, downloads).map(|text| format!("{text}. 'ldm slow off' ends it"));
    let when_done = when_done(status, now).map(|text| format!("{text}. 'ldm when-done nothing' stops that"));
    [waiting, slow, when_done].into_iter().flatten().collect()
}

pub fn change_slow(on: Option<bool>, json: bool, out: &mut impl Write) -> Result<(), Error> {
    if let Some(on) = on {
        let patch = SettingsPatch { slow_now: Some(on), ..SettingsPatch::default() };
        connect()?.call::<UpdateSettings>(patch)?;
    }
    let Snapshot { settings, status, .. } = snapshot()?;
    if json {
        let state = serde_json::json!({
            "is_slow": status.is_slow, "slow_now": settings.slow_now, "slow_limit": settings.slow_limit,
            "slow_hours": settings.slow_hours,
        });
        return Ok(print_json(out, &state)?);
    }
    writeln!(out, "{}", slow_text(&settings, status.is_slow))?;
    Ok(())
}

fn slow_text(settings: &Settings, is_slow: bool) -> String {
    let limit = format::speed(settings.slow_limit);
    let hours = calendar::window_text(&settings.slow_hours);
    match (is_slow, settings.slow_now) {
        (true, true) => format!("Slow mode is on: {limit} at most."),
        (true, false) => format!(
            "Slow mode is on: {limit} at most, because of its hours ({hours}). \
             'ldm settings slow-hours off' ends that."
        ),
        (false, _) if settings.slow_hours.is_on => format!("Slow mode is off until its hours ({hours})."),
        (false, _) => "Slow mode is off.".into(),
    }
}

pub fn change_when_done(action: Option<WhenDone>, json: bool, out: &mut impl Write) -> Result<(), Error> {
    let status = match action {
        Some(action) => connect()?.call::<SetWhenDone>(WhenDoneParams { action })?,
        None => snapshot()?.status,
    };
    if json {
        return Ok(print_json(out, &status)?);
    }
    match when_done(&status, calendar::now()) {
        Some(text) => writeln!(out, "{text}. 'ldm when-done nothing' stops that.")?,
        None => writeln!(out, "When everything is done, nothing happens.")?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use ldm_ipc::types::TimeWindow;

    use super::*;
    use crate::output::tests::info;

    const NOW: u64 = 1_798_027_200;

    #[test]
    fn only_what_matters_right_now_is_told() {
        let status = EngineStatus {
            waits_until: Some(NOW + 3600),
            is_slow: true,
            when_done: WhenDone::ShutDown,
            when_done_at: Some(NOW + 43),
        };
        let downloads = vec![
            info(1, "a", DownloadState::Queued, 0, None),
            info(2, "b", DownloadState::Downloading, 0, None),
        ];
        let mut snapshot = Snapshot { downloads, settings: Settings::default(), status };
        let notes = |snapshot: &Snapshot| super::notes(snapshot, NOW);
        assert_eq!(
            notes(&snapshot),
            [
                "Downloads wait until 13:00. 'ldm start <id> --now' does not wait",
                "Slow mode is on: 1.0 MB/s at most. 'ldm slow off' ends it",
                "Shuts down in 43 seconds. 'ldm when-done nothing' stops that",
            ]
        );
        snapshot.downloads.clear();
        assert_eq!(notes(&snapshot).len(), 1);
        snapshot.status = EngineStatus { when_done: WhenDone::Sleep, ..EngineStatus::default() };
        assert_eq!(
            when_done(&snapshot.status, NOW).unwrap(),
            "When everything is done, the computer goes to sleep"
        );
        snapshot.status = EngineStatus::default();
        assert!(notes(&snapshot).is_empty());
    }

    #[test]
    fn slow_mode_names_its_reason() {
        let window = TimeWindow { is_on: true, ..Settings::default().slow_hours };
        let by_clock = Settings { slow_hours: window, ..Settings::default() };
        assert!(slow_text(&by_clock, true).contains("because of its hours (09:00-17:00)"));
        assert!(slow_text(&by_clock, false).contains("off until its hours"));
        assert_eq!(slow_text(&Settings::default(), false), "Slow mode is off.");
    }
}
