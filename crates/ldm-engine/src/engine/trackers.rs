//! More trackers for public torrents, from lists that others keep up to date.
//!
//! Nobody is asked before a torrent runs, and then once a day.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use ldm_types::Settings;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use url::Url;

use super::{Inner, State};

const LIFE: u64 = 86_400;
const PAUSE_AFTER_FAILURE: u64 = 3600;
const MAX_LIST: usize = 256 * 1024;
const MAX_ADDRESS: usize = 200;
const MAX_PER_LIST: usize = 200;
/// Each running torrent asks all of them.
const MAX_TRACKERS: usize = 40;

/// By their addresses.
pub(crate) type TrackerLists = BTreeMap<String, TrackerList>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct TrackerList {
    fetched_at: u64,
    trackers: Vec<String>,
    #[serde(skip)]
    failed_at: Option<u64>,
}

impl TrackerList {
    /// A clock that was wrong for a while must not keep an old list for years.
    fn is_due(&self, now: u64) -> bool {
        let is_within = |since: u64, time: u64| (since..since.saturating_add(time)).contains(&now);
        !is_within(self.fetched_at, LIFE)
            && !self.failed_at.is_some_and(|failed_at| is_within(failed_at, PAUSE_AFTER_FAILURE))
    }

    fn next_at(&self, now: u64) -> u64 {
        let failed = self.failed_at.map_or(0, |failed_at| failed_at.saturating_add(PAUSE_AFTER_FAILURE));
        self.fetched_at.saturating_add(LIFE).max(failed).max(now + 1)
    }
}

pub(super) struct Lists {
    /// `None` until the saved ones are read.
    known: Mutex<Option<TrackerLists>>,
    is_fetching: AtomicBool,
    trackers: watch::Sender<Arc<[String]>>,
}

impl Default for Lists {
    fn default() -> Self {
        Self {
            known: Mutex::default(),
            is_fetching: AtomicBool::new(false),
            trackers: watch::Sender::new(Arc::default()),
        }
    }
}

impl Lists {
    pub fn subscribe(&self) -> watch::Receiver<Arc<[String]>> {
        self.trackers.subscribe()
    }

    /// Hands out what is known, in the order of the lists.
    fn publish(&self, settings: &Settings) {
        let known = self.known.lock().unwrap();
        let mut trackers: Vec<String> = Vec::new();
        for list in settings.tracker_lists.iter().filter(|_| settings.extra_trackers) {
            for tracker in
                known.iter().flatten().filter(|(url, _)| *url == list).flat_map(|(_, l)| &l.trackers)
            {
                if trackers.len() < MAX_TRACKERS && !trackers.contains(tracker) {
                    trackers.push(tracker.clone());
                }
            }
        }
        self.trackers.send_if_modified(|current| {
            let is_new = current[..] != trackers[..];
            if is_new {
                *current = trackers.into();
            }
            is_new
        });
    }
}

impl Inner {
    /// Fetches lists that are old, as long as a torrent runs. Tells when the next one will be.
    pub(super) fn follow_trackers(self: &Arc<Self>, state: &State, now: u64) -> Option<u64> {
        let lists = &self.torrents.lists;
        let settings = &state.settings;
        let mut torrents = state.downloads.values().filter(|entry| entry.record.torrent.is_some());
        let is_needed = settings.extra_trackers
            && !settings.tracker_lists.is_empty()
            && torrents.any(|entry| entry.live.is_some());
        lists.publish(settings);
        if !is_needed || lists.is_fetching.load(Ordering::Acquire) {
            return None;
        }
        let is_due = match &*lists.known.lock().unwrap() {
            None => true,
            Some(known) => {
                let known = |url| known.get(url).cloned().unwrap_or_default();
                if settings.tracker_lists.iter().all(|url| !known(url).is_due(now)) {
                    return settings.tracker_lists.iter().map(|url| known(url).next_at(now)).min();
                }
                true
            }
        };
        if is_due {
            lists.is_fetching.store(true, Ordering::Release);
            let inner = self.clone();
            let urls = settings.tracker_lists.clone();
            self.runtime.spawn(async move { inner.fetch_trackers(urls, now).await });
        }
        None
    }

    async fn fetch_trackers(self: Arc<Self>, urls: Vec<String>, now: u64) {
        let lists = &self.torrents.lists;
        if lists.known.lock().unwrap().is_none() {
            let inner = self.clone();
            let saved =
                self.runtime.spawn_blocking(move || inner.store.read().unwrap().load_trackers()).await;
            *lists.known.lock().unwrap() = Some(saved.unwrap_or_default());
        }
        let is_due = |url: &String| {
            let known = lists.known.lock().unwrap();
            known.iter().flatten().find(|(known, _)| *known == url).is_none_or(|(_, list)| list.is_due(now))
        };
        let mut has_changed = false;
        for url in urls.iter().filter(|url| is_due(url)) {
            // The addresses are the user's own choice, and may be in their own network.
            let answer = self.fetcher(false).fetch(url, &[], MAX_LIST).await;
            let trackers = match &answer {
                Ok(answer) if answer.status == 200 => read(&String::from_utf8_lossy(&answer.body)),
                _ => Vec::new(),
            };
            let mut known = lists.known.lock().unwrap();
            let list = known.get_or_insert_default().entry(url.clone()).or_default();
            // An empty answer or an error page is worse than an old list.
            if trackers.is_empty() {
                list.failed_at = Some(now);
            } else {
                *list = TrackerList { fetched_at: now, trackers, failed_at: None };
                has_changed = true;
            }
        }
        if has_changed {
            let mut known = lists.known.lock().unwrap().clone().unwrap_or_default();
            known.retain(|url, _| urls.contains(url));
            let inner = self.clone();
            let saving = move || inner.store.read().unwrap().save_trackers(&known);
            let _ = self.runtime.spawn_blocking(saving).await;
        }
        lists.is_fetching.store(false, Ordering::Release);
        self.follow_plans(&mut self.lock());
    }
}

/// One address in each line, between empty ones.
fn read(list: &str) -> Vec<String> {
    let is_tracker = |line: &&str| {
        line.len() <= MAX_ADDRESS
            && Url::parse(line).is_ok_and(|url| {
                matches!(url.scheme(), "udp" | "http" | "https")
                    && url.has_host()
                    && url.username().is_empty()
            })
    };
    list.lines().map(str::trim).filter(is_tracker).take(MAX_PER_LIST).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        let list = "udp://a.example:1337/announce\r\n\r\n# comment\nhttps://b.example/announce\n\
                    wss://c.example\nfile:///etc/passwd\nhttp://user@d.example/announce\nnonsense\n";
        assert_eq!(read(list), ["udp://a.example:1337/announce", "https://b.example/announce"]);
        assert!(read("<!doctype html><title>404</title>").is_empty());
        assert_eq!(read(&"udp://a.example:1/announce\n".repeat(1000)).len(), MAX_PER_LIST);
    }

    #[test]
    fn once_a_day() {
        let list = TrackerList { fetched_at: 1_000_000, ..TrackerList::default() };
        assert!(!list.is_due(1_000_000 + LIFE - 1) && list.is_due(1_000_000 + LIFE));
        assert!(list.is_due(999_999));
        let failed = TrackerList { failed_at: Some(2_000_000), ..list };
        assert!(!failed.is_due(2_000_001) && failed.is_due(2_000_000 + PAUSE_AFTER_FAILURE));
        assert_eq!(failed.next_at(2_000_001), 2_000_000 + PAUSE_AFTER_FAILURE);
    }
}
