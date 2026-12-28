//! Measures the running downloads once a second, and shares a limited speed among them.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

use ldm_types::{DownloadDetails, DownloadId, MAP_CELLS, Source, SourceState, Stats};
use tokio::time::{Instant, MissedTickBehavior, interval_at};
use url::Url;

use super::{Engine, Entry, Inner, State, now, run_blocking};
use crate::checksum::Checksum;
use crate::mirrors::{Mirror, SWITCHED_OFF};
use crate::segments::map;
use crate::sharing::{Claim, divide};
use crate::sources::Member;
use crate::{Result, disk};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const SAMPLES_PER_SAVE: u32 = 30;

impl Engine {
    /// For a view of one download, called about once a second.
    pub fn details(&self, id: DownloadId) -> Result<DownloadDetails> {
        if let Some(details) = self.torrent_details(id)? {
            return Ok(details);
        }
        if let Some(details) = self.media_details(id)? {
            return Ok(details);
        }
        let mut state = self.inner.lock();
        let uses_mirrors = state.settings.use_mirrors;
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
        let average_speed = record.downloaded().max(info.downloaded).checked_div(record.active_seconds);
        let sources = entry.sources(uses_mirrors);
        let record = &entry.record;
        Ok(DownloadDetails {
            id,
            map: total.map(|total| map(&spans, total, MAP_CELLS)).unwrap_or_default(),
            speed_history: entry.history.samples(),
            connections: parts,
            sources,
            // Whole seconds make it look faster than it was.
            average_speed: average_speed.map_or(info.speed, |speed| speed.min(record.peak_speed)),
            peak_speed: record.peak_speed,
            active_seconds: record.active_seconds,
            checksum: record.checksums().first().map(Checksum::to_string),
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
        let (is_over, acquitted) = {
            let mut state = inner.lock();
            state.measure(tick);
            state.share_speed();
            let had_suspects = state.has_suspects();
            let acquitted = state.end_trials();
            if had_suspects {
                // Others have waited for that.
                inner.start_queued(&mut state);
            }
            let is_over = state.downloads.values().all(|entry| entry.live.is_none());
            state.is_measuring = !is_over;
            (is_over, acquitted)
        };
        let _ = inner.save_all(&acquitted).await;
        samples += 1;
        if is_over || samples % SAMPLES_PER_SAVE == 0 {
            inner.save_statistics().await;
            inner.save_torrents().await;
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
    pub(super) fn share_speed(&self) {
        let limit = self.plans.speed_limit(&self.settings);
        let loading = || self.downloads.values().filter(|entry| entry.record.state.is_active());
        let live = || loading().filter_map(|entry| Some((entry, entry.live.as_ref()?)));
        if limit == 0 {
            live().for_each(|(_, live)| live.shared.share.set_rate(0));
            return;
        }
        let claims: Vec<Claim> = live()
            .map(|(entry, live)| {
                let (speed, share) = if entry.is_waiting_for_peers() || entry.is_processing_media() {
                    // As if it had far more than it can use.
                    (1, u64::MAX)
                } else if entry.is_settling_media() {
                    (0, 0)
                } else {
                    (live.shared.speed.load(Ordering::Relaxed), live.shared.share.rate())
                };
                Claim { priority: entry.record.priority, speed, share }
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

    fn sources(&self, uses_mirrors: bool) -> Vec<Source> {
        let record = &self.record;
        let (received, foreign) = match &self.live {
            Some(live) => {
                let segments = live.shared.segments.lock().unwrap();
                (segments.received(), segments.foreign().to_vec())
            }
            None => (record.downloaded(), record.foreign.clone()),
        };
        let from_mirror = |index: usize| -> u64 {
            let stretches = foreign.iter().filter(|stretch| stretch.source == index);
            let before = record.mirrors.get(index - 1).map_or(0, |mirror| mirror.downloaded);
            before + stretches.map(|s| s.end - s.start).sum::<u64>()
        };
        let mut sources = match &self.live {
            Some(live) => {
                let sources = live.shared.sources.lock().unwrap();
                let describe = |member: &Member| Source {
                    host: host_of(&member.source.url),
                    role: member.role,
                    state: member.state(),
                    connections: member.connections() as u32,
                    speed: member.speed() as u64,
                    downloaded: 0,
                    note: member.note(),
                };
                sources.members().iter().map(describe).collect()
            }
            None => {
                let origin = Source { host: host_of(&record.url), ..Source::default() };
                let describe = |mirror: &Mirror| Source {
                    host: host_of(&mirror.url),
                    role: mirror.role,
                    state: if mirror.is_refused { SourceState::Failed } else { SourceState::Idle },
                    note: mirror.note.clone(),
                    ..Source::default()
                };
                std::iter::once(origin).chain(record.mirrors.iter().map(describe)).collect::<Vec<_>>()
            }
        };
        let mut others = 0;
        for (index, source) in sources.iter_mut().enumerate().skip(1) {
            source.downloaded = from_mirror(index);
            others += source.downloaded;
            let is_announced = record.mirrors.get(index - 1).is_some_and(|mirror| mirror.is_announced);
            if is_announced && !uses_mirrors && record.finished_at.is_none() {
                source.note.get_or_insert_with(|| SWITCHED_OFF.to_owned());
            }
        }
        // A mirror may have written something in the meantime.
        sources[0].downloaded = received.saturating_sub(others);
        sources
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
