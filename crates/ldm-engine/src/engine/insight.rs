//! Measures the running downloads once a second, and shares a limited speed among them.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

use ldm_types::{Connection, DownloadDetails, DownloadId, MAP_CELLS, Source, SourceRole, SourceState, Stats};
use tokio::time::{Instant, MissedTickBehavior, interval_at};
use url::Url;

use super::{Engine, Entry, Inner, State, now, run_blocking};
use crate::segments::map;
use crate::sharing::{Claim, divide};
use crate::{Result, disk};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const SAMPLES_PER_SAVE: u32 = 30;

impl Engine {
    /// For a view of one download, called about once a second.
    pub fn details(&self, id: DownloadId) -> Result<DownloadDetails> {
        if let Some(details) = self.torrent_details(id)? {
            return Ok(details);
        }
        let mut state = self.inner.lock();
        let entry = state.entry(id)?;
        let record = &entry.record;
        let total = record.remote.as_ref().and_then(|remote| remote.total);
        let (spans, parts) = match &entry.live {
            Some(live) => {
                let segments = live.shared.segments.lock().unwrap();
                (segments.spans(), segments.in_progress())
            }
            None => (record.spans.clone(), Vec::new()),
        };
        let info = entry.info();
        let is_running = info.connections > 0;
        let origin = Source {
            host: host_of(&record.url),
            role: SourceRole::Origin,
            state: if is_running { SourceState::Active } else { SourceState::Idle },
            connections: info.connections,
            speed: info.speed,
            downloaded: info.downloaded,
            note: None,
        };
        Ok(DownloadDetails {
            id,
            map: total.map(|total| map(&spans, total, MAP_CELLS)).unwrap_or_default(),
            speed_history: entry.history.samples(),
            connections: parts
                .into_iter()
                .map(|(start, position, end, speed)| Connection { source: 0, start, position, end, speed })
                .collect(),
            sources: vec![origin],
            average_speed: info.downloaded.checked_div(record.active_seconds).unwrap_or(info.speed),
            peak_speed: record.peak_speed,
            active_seconds: record.active_seconds,
            checksum: record.checksum.clone(),
            ..DownloadDetails::default()
        })
    }

    /// All downloads together.
    pub async fn stats(&self) -> Stats {
        let (mut stats, directory) = {
            let state = self.inner.lock();
            let speeds = state.downloads.values().filter_map(|entry| entry.live.as_ref());
            let stats = Stats {
                speed: speeds.map(|live| live.shared.speed.load(Ordering::Relaxed)).sum(),
                upload_speed: state.upload_speed(),
                speed_history: state.history.until(Instant::now()),
                upload_history: state.upload_history.until(Instant::now()),
                hours: state.statistics.hours(),
                total_downloaded: state.statistics.downloaded,
                total_uploaded: state.statistics.uploaded,
                total_files: state.statistics.files,
                ..Stats::default()
            };
            (stats, state.settings.download_dir.clone())
        };
        stats.free_space = run_blocking(&self.inner.runtime, move || disk::free_space(&directory)).await.ok();
        stats
    }
}

impl Inner {
    /// Call after something has started. Ends by itself when nothing runs any more.
    pub(super) fn measure_regularly(self: &Arc<Self>, state: &mut State) {
        if !std::mem::replace(&mut state.is_measuring, true) {
            self.runtime.spawn(measure_regularly(Arc::downgrade(self)));
        }
    }

    pub(super) async fn save_statistics(self: &Arc<Self>) {
        let inner = self.clone();
        let saved = run_blocking(&self.runtime, move || {
            let _lane = inner.save_lanes[0].lock().unwrap();
            let store = inner.store.read().unwrap();
            let statistics = inner.lock().statistics.clone();
            store.save_statistics(&statistics)
        });
        if let Err(error) = saved.await {
            eprintln!("cannot save the statistics: {error}");
        }
    }
}

async fn measure_regularly(inner: Weak<Inner>) {
    let mut ticks = interval_at(Instant::now() + SAMPLE_INTERVAL, SAMPLE_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut samples = 0;
    loop {
        let tick = ticks.tick().await;
        let Some(inner) = inner.upgrade() else { return };
        let is_over = {
            let mut state = inner.lock();
            state.measure(tick);
            state.share_speed();
            let is_over = state.downloads.values().all(|entry| entry.live.is_none());
            state.is_measuring = !is_over;
            is_over
        };
        samples += 1;
        if is_over || samples % SAMPLES_PER_SAVE == 0 {
            inner.save_statistics().await;
        }
        if is_over {
            return;
        }
    }
}

impl State {
    fn upload_speed(&self) -> u64 {
        self.downloads.values().map(|entry| entry.info().upload_speed).sum()
    }

    fn measure(&mut self, tick: Instant) {
        let (mut received, mut sent) = (0, 0);
        for entry in self.downloads.values_mut() {
            let (new, given) = entry.measure_both(tick);
            (received, sent) = (received + new, sent + given);
        }
        let since = self.measured.replace(tick).unwrap_or(tick - SAMPLE_INTERVAL);
        // What ended since the last tick is in there as well.
        let received = received + std::mem::take(&mut self.received_since);
        let sent = sent + std::mem::take(&mut self.sent_since);
        self.history.push(tick, per_second(received, tick - since));
        self.upload_history.push(tick, per_second(sent, tick - since));
        self.statistics.count(now(), received, sent, 0);
    }

    /// Without a limit, lower priorities only get fewer connections.
    fn share_speed(&self) {
        let limit = self.settings.speed_limit;
        let loading = || self.downloads.values().filter(|entry| entry.record.state.is_active());
        let live = || loading().filter_map(|entry| Some((entry, entry.live.as_ref()?)));
        if limit == 0 {
            live().for_each(|(_, live)| live.shared.share.set_rate(0));
            return;
        }
        let claims: Vec<Claim> = live()
            .map(|(entry, live)| match entry.is_waiting_for_peers() {
                // As if it had far more than it can use.
                true => Claim { priority: entry.record.priority, speed: 1, share: u64::MAX },
                false => Claim {
                    priority: entry.record.priority,
                    speed: live.shared.speed.load(Ordering::Relaxed),
                    share: live.shared.share.rate(),
                },
            })
            .collect();
        for ((_, live), share) in live().zip(divide(limit, &claims)) {
            live.shared.share.set_rate(share);
        }
    }
}

impl Entry {
    /// What has arrived and what was sent since the last time.
    pub(super) fn measure_both(&mut self, now: Instant) -> (u64, u64) {
        let time = self.live.as_ref().map(|live| now.saturating_duration_since(live.measured));
        (self.measure(now), self.measure_upload(now, time.unwrap_or_default()))
    }

    /// Returns what has arrived since the last time.
    pub(super) fn measure(&mut self, now: Instant) -> u64 {
        let Some(live) = &mut self.live else { return 0 };
        let received = live.shared.received.load(Ordering::Relaxed);
        let new = received - std::mem::replace(&mut live.measured_bytes, received);
        let time = now.saturating_duration_since(std::mem::replace(&mut live.measured, now));
        let speed = per_second(new, time);
        self.history.push(now, speed);
        live.active_time += time;
        self.record.active_seconds = live.active_before + live.active_time.as_secs();
        self.record.peak_speed = self.record.peak_speed.max(speed);
        new
    }
}

pub(super) fn per_second(bytes: u64, time: Duration) -> u64 {
    // A few packets right after the start say nothing about the speed.
    (bytes as f64 / time.as_secs_f64().max(0.2)) as u64
}

fn host_of(url: &str) -> String {
    Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default()
}
