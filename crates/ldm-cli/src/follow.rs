//! Live progress of running downloads.

use std::io::{self, IsTerminal, Write};
use std::time::{Duration, Instant};

use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, EngineEvent};
use ldm_ipc::{Client, Error as IpcError, Notification};

use crate::output::{clean, cut, describe, fit, percent, width};
use crate::platform;
use crate::{Error, no_download};

const REDRAW_INTERVAL: Duration = Duration::from_millis(100);
const FALLBACK_SIZE: (usize, usize) = (80, 24);

/// Returns whether every download completed. An empty `ids` means everything that is running.
pub fn follow(client: Client, ids: &[DownloadId]) -> Result<bool, Error> {
    client.set_timeout(None).map_err(IpcError::from)?;
    let mut events = client.subscribe()?;
    let mut tracker: Option<Tracker> = None;
    let mut view = View::new();
    loop {
        let notification = match events.wait() {
            Ok(Notification::Shutdown) | Err(IpcError::Disconnected) => {
                let message = "the download engine stopped; downloads continue the next time it runs";
                return Err(Error::Failed(message.into()));
            }
            notification => notification?,
        };
        match (notification, &mut tracker) {
            (Notification::Snapshot(snapshot), None) => {
                tracker = Some(Tracker::new(snapshot.downloads, ids)?);
            }
            (Notification::Snapshot(snapshot), Some(tracker)) => tracker.replace(snapshot.downloads),
            (Notification::Event(event), Some(tracker)) => tracker.apply(event),
            (Notification::Event(_), None) | (Notification::Shutdown, _) => {}
        }
        let Some(tracker) = &tracker else { continue };
        if tracker.items.is_empty() {
            writeln!(io::stdout(), "Nothing is running.")?;
            return Ok(true);
        }
        let done = tracker.items.iter().all(Item::is_done);
        view.show(&tracker.items, done)?;
        if done {
            return Ok(tracker.items.iter().all(|item| item.info.state.has_file()));
        }
    }
}

struct Item {
    info: DownloadInfo,
    removed: bool,
}

impl Item {
    fn is_done(&self) -> bool {
        self.removed || self.info.state.is_finished() || self.info.state.has_file()
    }

    fn describe(&self) -> String {
        if self.removed { "Removed".into() } else { describe(&self.info) }
    }
}

struct Tracker {
    items: Vec<Item>,
}

impl Tracker {
    fn new(downloads: Vec<DownloadInfo>, ids: &[DownloadId]) -> Result<Self, Error> {
        if let Some(id) = ids.iter().find(|id| !downloads.iter().any(|info| info.id == **id)) {
            return Err(no_download(*id));
        }
        let wanted = |info: &DownloadInfo| {
            if ids.is_empty() {
                info.state.can_pause() && !info.state.has_file()
            } else {
                ids.contains(&info.id)
            }
        };
        let items = downloads.into_iter().filter(wanted).map(|info| Item { info, removed: false }).collect();
        Ok(Self { items })
    }

    fn replace(&mut self, downloads: Vec<DownloadInfo>) {
        for item in &mut self.items {
            match downloads.iter().find(|info| info.id == item.info.id) {
                Some(info) => item.info = info.clone(),
                None => item.removed = true,
            }
        }
    }

    fn apply(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::Added(info) | EngineEvent::Updated(info) => {
                if let Some(item) = self.items.iter_mut().find(|item| item.info.id == info.id) {
                    item.info = info;
                }
            }
            EngineEvent::Removed(id) => {
                if let Some(item) = self.items.iter_mut().find(|item| item.info.id == id) {
                    item.removed = true;
                }
            }
            EngineEvent::Settings(_) | EngineEvent::Status(_) => {}
        }
    }
}

enum View {
    Terminal { drawn_lines: usize, last_draw: Option<Instant>, states: Vec<DownloadState> },
    Plain { printed: Vec<Printed> },
}

/// What a plain-text line last reported for a download.
#[derive(Clone, Copy, PartialEq)]
struct Printed {
    state: DownloadState,
    removed: bool,
    step: u64,
}

impl View {
    fn new() -> Self {
        if io::stdout().is_terminal() && platform::can_redraw() {
            eprintln!("Ctrl-C leaves this view, the downloads continue.");
            Self::Terminal { drawn_lines: 0, last_draw: None, states: Vec::new() }
        } else {
            Self::Plain { printed: Vec::new() }
        }
    }

    fn show(&mut self, items: &[Item], last: bool) -> io::Result<()> {
        let mut out = io::stdout().lock();
        match self {
            Self::Terminal { drawn_lines, last_draw, states } => {
                let new_states: Vec<_> = items.iter().map(|item| item.info.state).collect();
                let recent = last_draw.is_some_and(|time| time.elapsed() < REDRAW_INTERVAL);
                if recent && !last && *states == new_states {
                    return Ok(());
                }
                let (columns, rows) = terminal_size();
                let lines = lines(items, columns, if last { usize::MAX } else { rows - 1 });
                let mut frame = String::new();
                if *drawn_lines > 0 {
                    frame.push_str(&format!("\x1b[{drawn_lines}A"));
                }
                for line in &lines {
                    frame.push_str(&format!("\r\x1b[K{line}\n"));
                }
                frame.push_str("\x1b[J");
                out.write_all(frame.as_bytes())?;
                (*drawn_lines, *last_draw, *states) = (lines.len(), Some(Instant::now()), new_states);
            }
            Self::Plain { printed } => {
                for (index, item) in items.iter().enumerate() {
                    let now =
                        Printed { state: item.info.state, removed: item.removed, step: step(&item.info) };
                    if printed.get(index) == Some(&now) {
                        continue;
                    }
                    match printed.get_mut(index) {
                        Some(before) => *before = now,
                        None => printed.push(now),
                    }
                    let percent = percent(&item.info);
                    writeln!(
                        out,
                        "{}  {percent}  {}  {}",
                        item.info.id,
                        clean(&item.info.filename),
                        item.describe()
                    )?;
                }
            }
        }
        out.flush()
    }
}

/// Plain output gets a line per 10 %, or per doubling when the length is unknown.
fn step(info: &DownloadInfo) -> u64 {
    match info.fraction() {
        Some(fraction) => (fraction * 10.0) as u64,
        None => info.downloaded.checked_ilog2().unwrap_or(0).max(20).into(),
    }
}

fn lines(items: &[Item], columns: usize, max: usize) -> Vec<String> {
    // Running downloads first when not everything fits.
    let mut order: Vec<&Item> = items.iter().collect();
    let overflow = order.len() > max;
    if overflow {
        order.sort_by_key(|item| item.is_done());
        order.truncate(max.saturating_sub(1));
    }
    let names: Vec<String> = order.iter().map(|item| clean(&item.info.filename)).collect();
    let longest = names.iter().map(|name| width(name)).max().unwrap_or(0);
    let name_width = longest.min(columns * 2 / 5);
    let bar_width = if columns >= 90 { 20 } else { 0 };
    let mut lines: Vec<String> = order
        .iter()
        .zip(&names)
        .map(|(item, name)| {
            let bar = bar(item.info.fraction(), bar_width);
            format!("{}  {bar}{}  {}", percent(&item.info), fit(name, name_width), item.describe())
        })
        .collect();
    if overflow {
        lines.push(format!("… and {} more", items.len() - order.len()));
    }
    // One column stays free: some terminals wrap as soon as the last one is used.
    lines.iter().map(|line| cut(line, columns.saturating_sub(1))).collect()
}

fn bar(fraction: Option<f64>, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let filled = (fraction.unwrap_or(0.0) * width as f64) as usize;
    format!("[{}{}]  ", "=".repeat(filled), " ".repeat(width - filled))
}

fn terminal_size() -> (usize, usize) {
    platform::terminal_size().filter(|&(columns, rows)| columns > 0 && rows > 1).unwrap_or(FALLBACK_SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::tests::info;

    fn item(id: u64, state: DownloadState, downloaded: u64) -> Item {
        Item { info: info(id, "file.iso", state, downloaded, Some(100)), removed: false }
    }

    #[test]
    fn follows_running_downloads_by_default() {
        let downloads = vec![
            info(1, "a", DownloadState::Completed, 1, Some(1)),
            info(2, "b", DownloadState::Queued, 0, None),
            info(3, "c", DownloadState::Paused, 0, None),
            info(4, "d", DownloadState::Seeding, 1, Some(1)),
        ];
        let tracker = Tracker::new(downloads.clone(), &[]).unwrap();
        assert_eq!(tracker.items.iter().map(|item| item.info.id).collect::<Vec<_>>(), [2]);
        assert_eq!(Tracker::new(downloads.clone(), &[1, 3]).unwrap().items.len(), 2);
        assert!(Tracker::new(downloads, &[1, 9]).is_err());
    }

    #[test]
    fn a_new_snapshot_reveals_removed_downloads() {
        let mut tracker = Tracker {
            items: vec![item(1, DownloadState::Downloading, 5), item(2, DownloadState::Queued, 0)],
        };
        tracker.replace(vec![info(2, "b", DownloadState::Completed, 100, Some(100))]);
        assert!(tracker.items[0].removed);
        assert!(tracker.items.iter().all(Item::is_done));
    }

    #[test]
    fn lines_fit_the_terminal() {
        let items: Vec<Item> = (1..=5).map(|id| item(id, DownloadState::Downloading, 50)).collect();
        for columns in [10, 40, 80, 200] {
            let lines = lines(&items, columns, 3);
            assert_eq!(lines.len(), 3);
            assert!(lines.iter().all(|line| width(line) < columns), "{lines:?}");
        }
        assert_eq!(lines(&items, 80, 3)[2], "… and 3 more");
        assert_eq!(lines(&items, 80, usize::MAX).len(), 5);
        assert!(lines(&items, 100, 9)[0].starts_with(" 50%  [==========          ]  file.iso  Downloading"));
    }
}
