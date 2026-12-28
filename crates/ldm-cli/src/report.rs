//! What is known about a download and about all of them, line by line. `ldm info` and
//! `ldm stats` print it, the full screen lets it scroll.

use ldm_ipc::types::{
    Category, DownloadDetails, DownloadInfo, DownloadState, Kind, Source, SourceRole, SourceState, Stats,
    format,
};

use crate::calendar::{self, Day};
use crate::chart::{self, Graph};
use crate::look::{Ink, Line, Look, push, span};
use crate::output::{clean, cut_middle, cut_with, describe, fit, percent, priority_name, width, wrap};
use crate::secret;

const LABEL: usize = 13;

#[derive(Debug, Clone, Copy)]
pub struct Page {
    pub width: usize,
    /// Unix seconds.
    pub now: u64,
    pub look: Look,
}

pub fn limit_text(limit: u64) -> String {
    if limit == 0 { "unlimited".into() } else { format::speed(limit) }
}

pub fn heading(title: &str, figures: &str) -> Line {
    let mut line = vec![span(title, Ink::Strong)];
    if !figures.is_empty() {
        line.push(span(format!("  {figures}"), Ink::Faint));
    }
    line
}

/// As many of the figures as fit, the most important first.
pub fn figures(title: &str, figures: &[String], columns: usize) -> Line {
    let fits = |count: &usize| width(title) + 2 + width(&figures[..*count].join(", ")) <= columns;
    let count = (0..=figures.len()).rev().find(fits).unwrap_or(0);
    heading(title, &figures[..count].join(", "))
}

/// State and progress in a few lines.
pub fn status(info: &DownloadInfo, page: Page) -> Vec<Line> {
    let ink = if info.state == DownloadState::Failed { Ink::Bad } else { Ink::Plain };
    let (symbol, symbol_ink) = page.look.state(info.state);
    let mut lines: Vec<Line> = wrap_parts(&describe(info), page.width.saturating_sub(2))
        .into_iter()
        .map(|line| vec![span("  ", Ink::Plain), span(line, ink)])
        .collect();
    lines[0][0] = span(format!("{symbol} "), symbol_ink);
    if let Some(fraction) = info.fraction().filter(|_| shows_progress(info)) {
        let mut line = progress(info, Some(fraction), page.width.saturating_sub(5), page.look);
        line.push(span(format!(" {}", percent(info)), Ink::Plain));
        lines.push(line);
    }
    lines
}

/// Keeps what stands between two dots on one line, if it fits.
fn wrap_parts(text: &str, columns: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for part in text.split(" · ") {
        let line = lines.last_mut().expect("starts with one");
        if line.is_empty() {
            line.push_str(part);
        } else if width(line) + 3 + width(part) <= columns {
            line.push_str(" · ");
            line.push_str(part);
        } else {
            lines.push(part.to_owned());
        }
    }
    lines.iter().flat_map(|line| wrap(line, columns)).collect()
}

pub fn shows_progress(info: &DownloadInfo) -> bool {
    !info.state.has_file() && info.state != DownloadState::Cancelled && info.fraction().is_some()
}

pub fn progress(info: &DownloadInfo, fraction: Option<f64>, width: usize, look: Look) -> Line {
    let ink = if info.state.is_active() { Ink::Accent } else { Ink::Plain };
    chart::progress(fraction, width, ink, look)
}

/// What to do next, below the status.
pub fn advice(text: &str, page: Page) -> Vec<Line> {
    let lines = wrap(&clean(text), page.width.saturating_sub(2)).into_iter();
    lines.map(|line| vec![span(format!("  {line}"), Ink::Faint)]).collect()
}

/// Everything about a download but the files and peers of a torrent.
pub fn overview(
    info: &DownloadInfo,
    details: &DownloadDetails,
    categories: &[Category],
    page: Page,
    height: usize,
) -> Vec<Line> {
    let sections = [
        speed(info, details, page, height),
        sent(info, details, page, height),
        parts(info, details, page),
        sources(info, details, page),
        about(info, details, categories, page),
    ];
    join(sections)
}

/// Empty sections are left out, the others get a line between them.
pub fn join(sections: impl IntoIterator<Item = Vec<Line>>) -> Vec<Line> {
    let mut lines = Vec::new();
    for section in sections.into_iter().filter(|section| !section.is_empty()) {
        if !lines.is_empty() {
            lines.push(Line::new());
        }
        lines.extend(section);
    }
    lines
}

fn is_moving(state: DownloadState) -> bool {
    state.is_active() || state == DownloadState::Seeding
}

fn speed(info: &DownloadInfo, details: &DownloadDetails, page: Page, height: usize) -> Vec<Line> {
    let mut figures = Vec::new();
    if details.average_speed > 0 && details.peak_speed > 0 {
        // Within the first second, the engine knows better how much arrived than how long it took.
        let average = details.average_speed.min(details.peak_speed);
        figures.push(format!("average {}", format::speed(average)));
    }
    if details.peak_speed > 0 {
        figures.push(format!("highest {}", format::speed(details.peak_speed)));
    }
    if info.speed_limit > 0 && !info.state.has_file() {
        figures.push(format!("limit {}", format::speed(info.speed_limit)));
    }
    let mut lines = vec![self::figures("Speed", &figures, page.width)];
    if info.state.is_active() && !details.speed_history.is_empty() {
        let graph = Graph {
            samples: &details.speed_history,
            limit: info.speed_limit,
            now: page.now,
            ink: Ink::Accent,
        };
        lines.extend(chart::graph(&graph, page.width, height, page.look));
    } else if figures.is_empty() {
        lines.clear();
    }
    lines
}

fn sent(info: &DownloadInfo, details: &DownloadDetails, page: Page, height: usize) -> Vec<Line> {
    if info.uploaded == 0 && details.upload_history.iter().all(|&speed| speed == 0) {
        return Vec::new();
    }
    let mut figures = vec![format::size(info.uploaded)];
    if info.upload_speed > 0 {
        figures.push(format!("now {}", format::speed(info.upload_speed)));
    }
    let mut lines = vec![heading("Sent", &figures.join(", "))];
    if is_moving(info.state) && !details.upload_history.is_empty() {
        let graph = Graph { samples: &details.upload_history, limit: 0, now: page.now, ink: Ink::Second };
        lines.extend(chart::graph(&graph, page.width, height.min(4), page.look));
    }
    lines
}

fn parts(info: &DownloadInfo, details: &DownloadDetails, page: Page) -> Vec<Line> {
    if details.map.is_empty() || info.state.has_file() || info.state == DownloadState::Cancelled {
        return Vec::new();
    }
    let rows = (details.map.len() / page.width.max(1)).clamp(1, 4);
    let total = info.total.unwrap_or(0);
    let figures = match details.connections.len() {
        0 => String::new(),
        count => format!("{}, {} marks where they are", connections(count), page.look.pick("►", "►", ">")),
    };
    let mut lines = vec![heading("Parts", &figures)];
    lines.extend(chart::map(&details.map, &details.connections, total, page.width, rows, page.look));
    lines
}

pub fn connections(count: usize) -> String {
    if count == 1 { "1 connection".into() } else { format!("{count} connections") }
}

fn sources(info: &DownloadInfo, details: &DownloadDetails, page: Page) -> Vec<Line> {
    let only_origin = details.sources.len() < 2;
    // Tells nothing new then.
    if only_origin && (info.kind == Kind::Torrent || info.connections == 0 || details.sources.is_empty()) {
        return Vec::new();
    }
    let received: u64 = details.sources.iter().map(|source| source.downloaded).sum();
    let has_roles = details.sources.iter().any(|source| source.role != SourceRole::Origin);
    let mut lines = vec![heading("Sources", "")];
    for source in &details.sources {
        lines.extend(self::source(source, received, has_roles, page));
    }
    lines
}

fn source(source: &Source, received: u64, has_roles: bool, page: Page) -> Vec<Line> {
    let look = page.look;
    let (symbol, ink) = match source.state {
        SourceState::Active => (look.pick("●", "•", "*"), Ink::Accent),
        SourceState::Idle => (look.pick("○", "○", "o"), Ink::Faint),
        SourceState::Slow => (look.pick("○", "○", "o"), Ink::Warn),
        SourceState::Failed => (look.pick("✗", "!", "!"), Ink::Bad),
    };
    let role = match source.role {
        SourceRole::Origin => "",
        SourceRole::Mirror => "mirror",
        SourceRole::Proxy => "proxy",
    };
    let doing = match source.state {
        SourceState::Active => connections(source.connections as usize),
        SourceState::Idle => "not in use".into(),
        SourceState::Slow => "too slow".into(),
        SourceState::Failed => "failed".into(),
    };
    let speed = if source.speed > 0 { format::speed(source.speed) } else { String::new() };
    let share = match (source.downloaded * 100).checked_div(received) {
        Some(share) if source.downloaded > 0 => format!("{share}%"),
        _ => String::new(),
    };
    let mut figures = format!("{doing:<14}  {speed:>10}  {share:>4}");
    if has_roles {
        figures = format!("{role:<6}  {figures}");
    }
    let room = page.width.saturating_sub(2);
    let host = clean(&source.host);
    let mut lines = Vec::new();
    // A narrow page gets the figures on a line of their own.
    let on_one_line = room >= width(&figures) + 2 + 20;
    let name_width = if on_one_line { room - width(&figures) - 2 } else { room };
    let name = cut_middle(&host, name_width, look.ellipsis());
    let mut line = vec![span(format!("{symbol} "), ink)];
    if on_one_line {
        let gap = " ".repeat(name_width - width(&name) + 2);
        line.push(span(format!("{name}{gap}{figures}"), Ink::Plain));
        lines.push(line);
    } else {
        line.push(span(name, Ink::Plain));
        lines.push(line);
        let parts = [role, &doing, &speed, &share];
        let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        lines.push(vec![span(format!("  {}", parts.join(", ")), Ink::Faint)]);
    }
    if let Some(note) = &source.note {
        lines.extend(
            wrap(&clean(note), room).into_iter().map(|note| vec![span(format!("  {note}"), Ink::Faint)]),
        );
    }
    lines
}

fn about(info: &DownloadInfo, details: &DownloadDetails, categories: &[Category], page: Page) -> Vec<Line> {
    let mut items: Vec<(&str, String)> = Vec::new();
    if let Some(media) = &details.media {
        items.extend([
            ("Title", clean(&media.title)),
            ("From", clean(&media.author)),
            ("Site", clean(&media.site)),
        ]);
        items.extend(media.duration.map(|seconds| ("Length", format::duration(seconds))));
        items.push(("Quality", clean(&media.quality)));
        items.retain(|(_, value)| !value.is_empty());
    }
    if !info.url.is_empty() {
        items.push(("Link", clean(&secret::mask(&info.url))));
    }
    if let Some(page) = info.page.as_ref().filter(|page| **page != info.url) {
        items.push(("Page", clean(page)));
    }
    items.push(("Folder", clean(&info.directory.to_string_lossy())));
    if let Some(folder) = &info.unpacked {
        items.push(("Unpacked", clean(&folder.to_string_lossy())));
    }
    if let Some(category) = categories.iter().find(|category| Some(&category.id) == info.category.as_ref()) {
        items.push(("Category", clean(&category.name)));
    }
    if let Some(start_at) = info.start_at {
        items.push(("Starts", calendar::moment(start_at)));
    }
    items.push(("Priority", priority_name(info.priority).into()));
    if info.created_at > 0 {
        items.push(("Added", calendar::moment(info.created_at)));
    }
    if let Some(finished) = info.finished_at.filter(|_| info.state.has_file()) {
        items.push(("Finished", calendar::moment(finished)));
    }
    if details.active_seconds > 0 {
        items.push(("Took", format::duration(details.active_seconds)));
    }
    if !info.state.has_file() && info.kind == Kind::Http {
        let answer = match info.resumable {
            Some(true) => "Yes",
            Some(false) => "No, it starts over after a pause",
            None => "Not known yet",
        };
        items.push(("Can resume", answer.into()));
    }
    if let Some(checksum) = &details.checksum {
        items.push(("Checksum", clean(checksum)));
    }
    if info.verified {
        items.push(("Verified", "Yes, the file matches its checksum".into()));
    } else if details.checksum.is_some() && !info.state.is_finished() {
        items.push(("Verified", "Checked at the end".into()));
    }
    if let Some(torrent) = &details.torrent {
        if !torrent.files.is_empty() {
            let chosen = torrent.files.iter().filter(|file| file.selected).count();
            items.push(("Files", format!("{chosen} of {} chosen", torrent.files.len())));
        }
        items.push(("Peers", format!("{} connected, {} known", torrent.peers.len(), torrent.known_peers)));
        if torrent.pieces > 0 {
            let length = format::size(torrent.piece_length.into());
            items.push(("Pieces", format!("{} of {length}", torrent.pieces)));
        }
        items.push(("Info hash", clean(&torrent.info_hash)));
        if torrent.is_private {
            items.push(("Private", "Yes, only its trackers name peers".into()));
        }
        items.extend(torrent.trackers.iter().map(|tracker| ("Tracker", clean(tracker))));
    }
    let mut lines = vec![heading("About", "")];
    for (label, value) in items {
        for (index, part) in wrap(&value, page.width.saturating_sub(LABEL)).into_iter().enumerate() {
            let label = if index == 0 { label } else { "" };
            lines.push(vec![span(format!("{label:<LABEL$}"), Ink::Faint), span(part, Ink::Plain)]);
        }
    }
    lines
}

pub fn peers(details: &DownloadDetails, page: Page) -> Vec<Line> {
    let Some(torrent) = &details.torrent else { return Vec::new() };
    let known = format!("{} connected, {} known", torrent.peers.len(), torrent.known_peers);
    let mut lines = vec![heading("Peers", &known)];
    let look = page.look;
    let room = page.width.saturating_sub(36).max(12);
    let (address_width, client_width) = if room >= 36 { (22, (room - 24).min(28)) } else { (room, 0) };
    for peer in &torrent.peers {
        let mut name = fit(&clean(&peer.address), address_width);
        if client_width > 0 {
            name.push_str(&format!("  {}", fit(&clean(&peer.client), client_width)));
        }
        let mut line = vec![span(name, Ink::Plain)];
        push(&mut line, &format!("  {:3.0}%", (peer.progress.clamp(0.0, 1.0) * 100.0).floor()), Ink::Plain);
        for (speed, symbol, ink) in [
            (peer.speed, look.pick("↓", "↓", "v"), Ink::Accent),
            (peer.upload_speed, look.pick("↑", "↑", "^"), Ink::Second),
        ] {
            let (symbol, speed) =
                if speed > 0 { (symbol, format::speed(speed)) } else { (" ", String::new()) };
            push(&mut line, &format!("  {symbol} "), ink);
            push(&mut line, &format!("{speed:>10}"), Ink::Plain);
        }
        lines.push(line);
    }
    lines
}

/// Bytes that the unfinished downloads still lack.
pub fn missing(downloads: &[DownloadInfo]) -> u64 {
    let waits = |info: &&DownloadInfo| !info.state.is_finished() && !info.state.has_file();
    let missing = |info: &DownloadInfo| info.total.unwrap_or(0).saturating_sub(info.downloaded);
    downloads.iter().filter(waits).map(missing).sum()
}

/// `None` if there is enough or nothing is known.
pub fn lacking_space(stats: &Stats, missing: u64) -> Option<u64> {
    missing.checked_sub(stats.free_space?).filter(|&lacking| lacking > 0)
}

pub fn free_space(stats: &Stats, missing: u64, page: Page) -> Vec<Line> {
    let Some(free) = stats.free_space else { return Vec::new() };
    let mut lines = vec![heading("Free space", &format::size(free))];
    if missing == 0 {
        lines.push(vec![span("The list needs nothing more.", Ink::Plain)]);
        return lines;
    }
    let bar = page.width.min(60);
    let lacking = lacking_space(stats, missing);
    let ink = if lacking.is_some() { Ink::Warn } else { Ink::Accent };
    lines.push(chart::progress(Some(missing as f64 / free.max(1) as f64), bar, ink, page.look));
    match lacking {
        Some(lacking) => {
            let text = format!(
                "The list needs {}, that is {} too much. Delete files or choose another folder.",
                format::size(missing),
                format::size(lacking)
            );
            let mark = span(format!("{} ", page.look.pick("▲", "▲", "!")), Ink::Warn);
            for (index, text) in wrap(&text, page.width.saturating_sub(2)).into_iter().enumerate() {
                let start = if index == 0 { mark.clone() } else { span("  ", Ink::Plain) };
                lines.push(vec![start, span(text, Ink::Strong)]);
            }
        }
        None => {
            lines.push(vec![span(format!("The list still needs {}.", format::size(missing)), Ink::Plain)]);
        }
    }
    lines
}

/// Downloaded today, in the last 7 and 31 days, and since the start.
pub fn totals(stats: &Stats, page: Page) -> Vec<Line> {
    let month = calendar::days(stats, 31, page.now);
    let sum = |count: usize| {
        month[month.len() - count..].iter().fold(Day::default(), |sum, day| Day {
            downloaded: sum.downloaded + day.downloaded,
            uploaded: sum.uploaded + day.uploaded,
            files: sum.files + day.files,
            ..sum
        })
    };
    let total = Day {
        downloaded: stats.total_downloaded,
        uploaded: stats.total_uploaded,
        files: u32::try_from(stats.total_files).unwrap_or(u32::MAX),
        ..Day::default()
    };
    let row = |label: &str, sums: Day| {
        let mut line = vec![span(format!("{label:<LABEL$}"), Ink::Faint)];
        push(&mut line, &format!("{:>9}", format::size(sums.downloaded)), Ink::Strong);
        let files = if sums.files == 1 { "1 file".into() } else { format!("{} files", sums.files) };
        push(&mut line, &format!("  {files}"), Ink::Plain);
        if sums.uploaded > 0 {
            push(&mut line, &format!("  {} sent", format::size(sums.uploaded)), Ink::Plain);
        }
        line
    };
    vec![
        heading("Downloaded", ""),
        row("Today", sum(1)),
        row("7 days", sum(7)),
        row("31 days", sum(31)),
        row("In total", total),
    ]
}

/// A bar for each day, one below the other.
pub fn days(stats: &Stats, count: usize, page: Page) -> Vec<Line> {
    let days = calendar::days(stats, count, page.now);
    let most = days.iter().map(|day| day.downloaded).max().unwrap_or(0).max(1);
    let bar = page.width.saturating_sub(LABEL + 11).clamp(8, 60);
    let mut lines = vec![heading(&format!("Last {count} days"), "")];
    for day in days.iter().rev() {
        let filled = (day.downloaded as f64 / most as f64 * bar as f64).round() as usize;
        let filled = if day.downloaded > 0 { filled.max(1) } else { 0 };
        let mut line = vec![span(format!("{} {:>6}  ", day.weekday(), day.date()), Ink::Faint)];
        push(&mut line, &page.look.pick("█", "█", "#").repeat(filled), Ink::Accent);
        push(&mut line, &" ".repeat(bar - filled), Ink::Plain);
        let size = if day.downloaded > 0 { format::size(day.downloaded) } else { "-".into() };
        push(&mut line, &format!("{size:>10}"), Ink::Plain);
        lines.push(line);
    }
    lines
}

/// Cuts lines that are too long for the page.
pub fn cut_lines(lines: &mut [Line], page: Page) {
    for line in lines {
        let mut left = page.width;
        for span in line.iter_mut() {
            let used = width(&span.text);
            if used > left {
                span.text = cut_with(&span.text, left, page.look.ellipsis());
            }
            left -= used.min(left);
        }
    }
}
