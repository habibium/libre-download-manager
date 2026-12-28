//! Draws the state of the app. Adapts from a small window to a very wide one.

use crossterm::event::KeyCode;
use ldm_ipc::types::{DownloadInfo, DownloadState, Priority, ToolOrigin, format};
use ratatui_core::layout::Rect;
use ratatui_core::style::Modifier;

use super::app::{App, Click, Confirm, Connection, Dialog, Filter, Split, Tab, View, is_unfinished, remedy};
use super::canvas::Canvas;
use super::files::scrolled;
use super::input::Input;
use super::menu::main_action;
use crate::chart::{self, Graph};
use crate::look::{Ink, Line, span};
use crate::output::{clean, percent, width, wrap};
use crate::plans;
use crate::report::{self, Page};
use crate::video::{need, tool_lines, whole_percent};

pub const MIN_WIDTH: u16 = 40;
pub const MIN_HEIGHT: u16 = 8;
/// From here on, details fit next to the list.
const SIDE_WIDTH: u16 = 112;
/// And from here on below it.
const BELOW_HEIGHT: u16 = 36;
/// Wider lines are hard to follow.
const MAX_PAGE: u16 = 110;
/// Below that, the speed needs the place of a tab.
const TABS_WIDTH: u16 = 62;

struct Hint {
    key: &'static str,
    label: &'static str,
    press: KeyCode,
}

fn hint(key: &'static str, label: &'static str, press: KeyCode) -> Hint {
    Hint { key, label, press }
}

/// `now` in Unix seconds.
pub fn draw(app: &mut App, canvas: &mut Canvas<'_>, now: u64) {
    let screen = canvas.buffer.area;
    if screen.width < MIN_WIDTH || screen.height < MIN_HEIGHT {
        let text =
            format!("Please make this window at least {MIN_WIDTH} columns wide and {MIN_HEIGHT} lines high.");
        for (y, line) in (0..screen.height).zip(wrap(&text, screen.width.into())) {
            canvas.text(0, y, screen.width, &line, Ink::Plain);
        }
        return;
    }
    draw_top(app, canvas, Rect { height: 1, ..screen }, now);
    let mut body = Rect { y: 1, height: screen.height - 2, ..screen };
    if let Some(height) = draw_banner(app, canvas, body, now) {
        body = Rect { y: body.y + height, height: body.height - height, ..body };
    }
    match app.view {
        View::Downloads => draw_downloads(app, canvas, body, now),
        View::Statistics => draw_statistics(app, canvas, body, now),
        View::Settings => draw_settings(app, canvas, body),
    }
    let bottom = Rect { y: screen.bottom() - 1, height: 1, ..screen };
    draw_dialog(app, canvas, Rect { height: screen.height - 1, ..screen });
    draw_bottom(app, canvas, bottom);
}

fn draw_top(app: &App, canvas: &mut Canvas<'_>, line: Rect, now: u64) {
    let mut x = line.x + 1;
    let tabs = [
        (View::Downloads, " Downloads "),
        (View::Statistics, " Statistics "),
        (View::Settings, " Settings "),
    ];
    // The one that is open always has a place, and the first one leads back.
    let left_out = if app.view == View::Settings { View::Statistics } else { View::Settings };
    for (view, label) in tabs {
        if line.width < TABS_WIDTH && view == left_out {
            continue;
        }
        let mut style = canvas.style(if app.view == view { Ink::Strong } else { Ink::Plain });
        if app.view == view {
            style = style.add_modifier(Modifier::REVERSED);
        }
        let used = canvas.styled(x, line.y, line.right().saturating_sub(x), label, style);
        canvas.zone(Rect { x, width: used, ..line }, Click::View(view));
        x += used + 1;
    }

    if !app.is_running() || app.connection != Connection::Connected {
        return;
    }
    let speed: u64 = app.downloads.iter().map(|info| info.speed).sum();
    let upload: u64 = app.downloads.iter().map(|info| info.upload_speed).sum();
    let room = line.right().saturating_sub(x + 1);
    let mut right = line.right() - 1;
    let (down, up) = (format::speed(speed), format::speed(upload));
    let down_width = canvas.width(&down) + 5;
    let up_width = if upload > 0 { canvas.width(&up) + 5 } else { 0 };
    // The graph gets what the figures leave.
    let columns = room.saturating_sub(down_width + up_width).min(line.width / 5).min(30);
    if columns >= 8 {
        let history = app.stats.as_ref().map(|stats| stats.speed_history.as_slice()).unwrap_or_default();
        let graph = chart::sparkline(history, columns.into(), now, canvas.look);
        right = canvas.right(right, line.y, &graph, Ink::Accent) - 1;
    }
    right = canvas.right(right, line.y, &down, Ink::Strong) - 1;
    right = canvas.right(right, line.y, canvas.look.pick("↓", "↓", "v"), Ink::Accent) - 2;
    if upload > 0 && right >= x + up_width {
        right = canvas.right(right, line.y, &up, Ink::Strong) - 1;
        canvas.right(right, line.y, canvas.look.pick("↑", "↑", "^"), Ink::Second);
    }
}

struct Banner {
    text: String,
    ink: Ink,
    button: Option<(&'static str, char)>,
}

/// Says why nothing moves, or what is about to happen, the most urgent first.
fn banners(app: &App, now: u64) -> Vec<Banner> {
    let banner = |text: String, ink: Ink, button| Banner { text, ink, button };
    let lost = match &app.connection {
        _ if app.downloads.is_empty() => None,
        Connection::Lost(error) => Some((clean(error), ("r Try again", 'r'))),
        Connection::Stopped => {
            Some(("The download engine was stopped. Downloads wait.".into(), ("r Start again", 'r')))
        }
        Connection::Starting | Connection::Connected => None,
    };
    if let Some((text, button)) = lost {
        return vec![banner(text, Ink::Warn, Some(button))];
    }
    if app.connection == Connection::Starting && !app.downloads.is_empty() {
        return vec![banner("Starting the download engine…".into(), Ink::Accent, None)];
    }
    if app.connection != Connection::Connected {
        return Vec::new();
    }
    let mut banners = Vec::new();
    let when_done = plans::when_done(&app.status, now);
    let is_counting = app.status.when_done_at.is_some();
    if let Some(text) = when_done.clone().filter(|_| is_counting) {
        banners.push(banner(text, Ink::Warn, Some(("w Cancel", 'w'))));
    }
    if let Some(text) = plans::waiting(&app.status, &app.downloads, now) {
        banners.push(banner(text, Ink::Accent, None));
    }
    if let Some(settings) = &app.settings
        && let Some(text) = plans::slow(&app.status, settings, &app.downloads)
    {
        let button = settings.slow_now.then_some(("S Switch off", 'S'));
        banners.push(banner(text, Ink::Accent, button));
    }
    if let Some(text) = when_done.filter(|_| !is_counting) {
        banners.push(banner(text, Ink::Accent, Some(("w Change", 'w'))));
    }
    banners
}

/// Above a list that may be out of date, or that waits for something.
fn draw_banner(app: &App, canvas: &mut Canvas<'_>, area: Rect, now: u64) -> Option<u16> {
    // The list matters more in a small window.
    let most = if area.height >= 16 { 3 } else { 1 };
    let mut y = area.y;
    for banner in banners(app, now).into_iter().take(most) {
        let reserved = banner.button.map_or(0, |(label, _)| label.len() as u16 + 2);
        let room = area.width.saturating_sub(4 + reserved);
        let lines = wrap(&banner.text, room.into());
        let height = (lines.len() as u16).min(3);
        let symbol = match banner.ink {
            Ink::Warn => canvas.look.pick("▲", "▲", "!"),
            _ => canvas.look.pick("●", "•", "*"),
        };
        canvas.text(1, y, 1, symbol, banner.ink);
        for (y, line) in (y..y + height).zip(&lines) {
            canvas.text(3, y, room, line, Ink::Strong);
        }
        if let Some((label, key)) = banner.button {
            let x = canvas.right(area.right() - 1, y, label, Ink::Strong);
            canvas.zone(Rect::new(x, y, label.len() as u16, 1), Click::Press(KeyCode::Char(key)));
        }
        y += height;
    }
    (y > area.y).then_some(y - area.y)
}

fn draw_downloads(app: &mut App, canvas: &mut Canvas<'_>, area: Rect, now: u64) {
    if app.downloads.is_empty() {
        app.split = Split::None;
        return draw_empty(app, canvas, area);
    }
    app.split = match area {
        area if area.width >= SIDE_WIDTH => Split::Side,
        area if area.height >= BELOW_HEIGHT => Split::Below,
        _ => Split::None,
    };
    if app.in_details_page() {
        return draw_details(app, canvas, Rect { x: 1, width: area.width - 2, ..area }, now);
    }
    draw_filters(app, canvas, Rect { height: 1, ..area });
    let area = Rect { y: area.y + 1, height: area.height - 1, ..area };
    let has_details = app.current().is_some();
    match app.split {
        Split::Side if has_details => {
            let details = (area.width * 9 / 20).clamp(52, 100);
            let list = Rect { width: area.width - details - 1, ..area };
            for y in area.top()..area.bottom() {
                canvas.text(list.right(), y, 1, canvas.look.pick("│", "│", "|"), Ink::Faint);
            }
            draw_list(app, canvas, list);
            let x = list.right() + 2;
            draw_details(app, canvas, Rect { x, width: area.right() - x - 1, ..area }, now);
        }
        Split::Below if has_details => {
            let wanted = app.visible().len() as u16 + 1;
            let height = wanted.clamp(6, area.height * 2 / 5);
            draw_list(app, canvas, Rect { height, ..area });
            canvas.horizontal(area.x, area.y + height, area.width, Ink::Faint);
            let y = area.y + height + 1;
            draw_details(
                app,
                canvas,
                Rect { x: 1, y, width: area.width - 2, height: area.bottom() - y },
                now,
            );
        }
        _ => draw_list(app, canvas, area),
    }
}

fn draw_empty(app: &App, canvas: &mut Canvas<'_>, area: Rect) {
    let (title, text) = match &app.connection {
        Connection::Starting => ("", "Starting the download engine…".to_owned()),
        Connection::Connected => ("No downloads", "Paste a link here, or press a to type one.".into()),
        Connection::Lost(error) => {
            ("Cannot reach the download engine", format!("{} Press r to try again.", sentence(&clean(error))))
        }
        Connection::Stopped => ("The download engine was stopped", "Press r to start it again.".into()),
    };
    draw_message(canvas, area, title, &text);
}

fn sentence(text: &str) -> String {
    if text.ends_with(['.', '…', '?']) { text.into() } else { format!("{text}.") }
}

fn draw_message(canvas: &mut Canvas<'_>, area: Rect, title: &str, text: &str) {
    let lines = wrap(text, area.width.saturating_sub(4).min(60).into());
    let height = lines.len() as u16 + 1;
    let top = area.y + area.height.saturating_sub(height) / 2;
    let title = (title.to_owned(), Ink::Strong);
    let lines = std::iter::once(title).chain(lines.into_iter().map(|line| (line, Ink::Plain)));
    for (y, (line, ink)) in (top..area.bottom()).zip(lines) {
        let used = canvas.width(&line);
        canvas.text(area.x + area.width.saturating_sub(used) / 2, y, area.width, &line, ink);
    }
}

fn draw_filters(app: &App, canvas: &mut Canvas<'_>, line: Rect) {
    let mut right = line.right() - 1;
    let missing = report::missing(&app.downloads);
    if let Some(lacking) = app.stats.as_ref().and_then(|stats| report::lacking_space(stats, missing)) {
        let text = format!("{} too little free space", format::size(lacking));
        if canvas.width(&text) + 45 < line.width {
            right = canvas.right(right, line.y, &text, Ink::Strong) - 2;
            canvas.text(right, line.y, 1, canvas.look.pick("▲", "▲", "!"), Ink::Warn);
            right -= 2;
        }
    }
    let shows_search = app.is_searching || !app.search.text.is_empty();
    let is_narrow = shows_search && line.width < 80;
    let mut x = line.x + 2;
    for (filter, label) in Filter::ALL.into_iter().zip(["All", "Active", "Finished"]) {
        if is_narrow && filter != app.filter {
            continue;
        }
        let text = format!("{label} {}", app.count(filter));
        let mut style = canvas.style(if app.filter == filter { Ink::Strong } else { Ink::Plain });
        if app.filter == filter {
            style = style.add_modifier(Modifier::UNDERLINED);
        }
        let used = canvas.styled(x, line.y, right.saturating_sub(x), &text, style);
        canvas.zone(Rect { x, width: used, ..line }, Click::Filter(filter));
        x += used + 3;
    }
    if !is_narrow {
        x = draw_categories(app, canvas, Rect { x, width: right.saturating_sub(x), ..line }, shows_search);
    }
    if shows_search {
        let used = canvas.text(x, line.y, right.saturating_sub(x), "Search ", Ink::Plain);
        let field = Rect { x: x + used, width: right.saturating_sub(x + used).min(40), ..line };
        draw_input(canvas, field, &app.search, app.is_searching, "");
    }
}

/// Those that have downloads, if there is room, or else the chosen one. Returns where the rest may begin.
fn draw_categories(app: &App, canvas: &mut Canvas<'_>, line: Rect, shows_search: bool) -> u16 {
    let used: Vec<(usize, bool, String)> = app
        .used_categories()
        .into_iter()
        .map(|(index, category, count)| {
            let is_chosen = app.category.as_ref() == Some(&category.id);
            (index, is_chosen, format!("{} {count}", clean(&category.name)))
        })
        .collect();
    if used.is_empty() && app.category.is_none() {
        return line.x;
    }
    let reserved = if shows_search { 30 } else { 0 };
    let all: u16 = used.iter().map(|(_, _, text)| canvas.width(text) + 3).sum::<u16>() + 2;
    let mut x = line.x + 2;
    if all + reserved <= line.width {
        canvas.text(x - 2, line.y, 1, canvas.look.pick("│", "│", "|"), Ink::Faint);
        for (index, is_chosen, text) in &used {
            let mut style = canvas.style(if *is_chosen { Ink::Strong } else { Ink::Plain });
            if *is_chosen {
                style = style.add_modifier(Modifier::UNDERLINED);
            }
            let columns = canvas.styled(x, line.y, line.right().saturating_sub(x), text, style);
            canvas.zone(Rect { x, width: columns, ..line }, Click::Category(*index));
            x += columns + 3;
        }
        return x;
    }
    let chosen = used.iter().find(|(_, is_chosen, _)| *is_chosen).map(|(_, _, text)| text.clone());
    let text = match (&app.category, chosen) {
        (None, _) => "t Type".to_owned(),
        (_, Some(text)) => text,
        (_, None) => "Nothing of this type".into(),
    };
    if canvas.width(&text) + 2 > line.width {
        return line.x;
    }
    let mut style = canvas.style(if app.category.is_some() { Ink::Strong } else { Ink::Plain });
    if app.category.is_some() {
        style = style.add_modifier(Modifier::UNDERLINED);
    }
    canvas.text(x - 2, line.y, 1, canvas.look.pick("│", "│", "|"), Ink::Faint);
    let columns = canvas.styled(x, line.y, line.right().saturating_sub(x), &text, style);
    canvas.zone(Rect { x, width: columns, ..line }, Click::Press(KeyCode::Char('t')));
    x + columns + 3
}

pub fn draw_input(canvas: &mut Canvas<'_>, line: Rect, input: &Input, focused: bool, hint: &str) {
    let style = canvas.style(Ink::Plain).add_modifier(Modifier::UNDERLINED);
    canvas.styled(line.x, line.y, line.width, &" ".repeat(line.width.into()), style);
    if input.text.is_empty() {
        let faint = canvas.style(Ink::Faint).add_modifier(Modifier::UNDERLINED);
        canvas.styled(line.x, line.y, line.width, hint, faint);
    }
    let (text, column) = input.window(line.width.into());
    let end = crate::output::prefix(text, line.width.into());
    canvas.styled(line.x, line.y, line.width, &text[..end], style);
    if focused {
        canvas.cursor = Some((line.x + column as u16, line.y).into());
    }
}

/// Where the parts of a row start. Those without room are missing.
struct Columns {
    name: u16,
    name_end: u16,
    size: Option<u16>,
    bar: Option<(u16, u16)>,
    percent: u16,
    speed: Option<u16>,
    left: Option<u16>,
    end: u16,
}

const SIZE: u16 = 9;
const PERCENT: u16 = 4;
const SPEED: u16 = 10;
const LEFT: u16 = 11;

impl Columns {
    fn new(area: Rect) -> Self {
        // The last column belongs to the scroll bar.
        let end = area.right() - 2;
        let mut x = end;
        let mut take = |width: u16| {
            x -= width;
            let start = x;
            x -= 2;
            start
        };
        let left = (area.width >= 58).then(|| take(LEFT));
        let speed = (area.width >= 44).then(|| take(SPEED));
        let percent = take(PERCENT);
        let bar = match area.width {
            0..70 => None,
            70..100 => Some(10),
            100..130 => Some(16),
            width => Some((width / 7).min(32)),
        };
        // One column between bar and percentage is enough.
        let bar = bar.map(|width| (take(width - 1), width));
        let size = (area.width >= 100).then(|| take(SIZE));
        Self { name: area.x + 4, name_end: x + 1, size, bar, percent, speed, left, end }
    }
}

fn draw_list(app: &mut App, canvas: &mut Canvas<'_>, area: Rect) {
    let columns = Columns::new(area);
    let rows = Rect { y: area.y + 1, height: area.height - 1, ..area };
    app.list_height = rows.height.into();

    let selected = app.selected;
    let is_focused = !app.in_details && app.dialog.is_none();
    let is_live = app.connection == Connection::Connected;
    let visible = app.visible();
    if visible.is_empty() {
        let search = clean(app.search.text.trim());
        let (title, text) = match app.filter {
            _ if !search.is_empty() => (format!("Nothing found for “{search}”"), "Esc ends the search."),
            _ if app.category.is_some() => ("Nothing of this type here".into(), "Esc shows all types."),
            Filter::Active => ("Nothing is running".into(), "f changes what is shown."),
            _ => ("Nothing has finished yet".into(), "f changes what is shown."),
        };
        return draw_message(canvas, rows, &title, text);
    }
    draw_header(canvas, area, &columns);
    let position = visible.iter().position(|info| Some(info.id) == selected).unwrap_or(0);
    let offset = scrolled(app.offset, position, rows.height.into(), visible.len());
    canvas.scrollbar(rows, offset, visible.len());
    for (y, info) in (rows.y..rows.bottom()).zip(visible.iter().skip(offset)) {
        let line = Rect { y, height: 1, width: rows.width - 1, ..rows };
        canvas.zone(line, Click::Row(info.id));
        let marks = Marks { is_selected: Some(info.id) == selected, is_focused, is_live };
        draw_row(canvas, line, info, &columns, marks);
    }
    app.offset = offset;
}

fn draw_header(canvas: &mut Canvas<'_>, line: Rect, columns: &Columns) {
    canvas.text(columns.name, line.y, columns.name_end - columns.name, "Name", Ink::Faint);
    if let Some(x) = columns.size {
        canvas.right(x + SIZE, line.y, "Size", Ink::Faint);
    }
    if let Some((x, width)) = columns.bar {
        canvas.text(x, line.y, width, "Progress", Ink::Faint);
    }
    if let Some(x) = columns.speed {
        canvas.right(x + SPEED, line.y, "Speed", Ink::Faint);
    }
    if let Some(x) = columns.left {
        canvas.right(x + LEFT, line.y, "Time left", Ink::Faint);
    }
}

#[derive(Clone, Copy)]
struct Marks {
    is_selected: bool,
    is_focused: bool,
    /// The engine is there, so that speeds are not from the past.
    is_live: bool,
}

fn draw_row(canvas: &mut Canvas<'_>, line: Rect, info: &DownloadInfo, columns: &Columns, marks: Marks) {
    let (y, look) = (line.y, canvas.look);
    if marks.is_selected {
        let ink = if marks.is_focused { Ink::Accent } else { Ink::Faint };
        canvas.text(line.x, y, 1, look.pick("▌", "▌", ">"), ink);
    }
    let (symbol, ink) = look.state(info.state);
    canvas.text(line.x + 2, y, 1, symbol, ink);

    let mut name_room = columns.name_end - columns.name;
    let priority = if is_unfinished(info) { look.priority(info.priority) } else { "" };
    if !priority.is_empty() {
        name_room -= 2;
    }
    let mut style =
        canvas.style(if info.state == DownloadState::Cancelled { Ink::Faint } else { Ink::Plain });
    if marks.is_selected {
        style = style.add_modifier(Modifier::BOLD);
        if marks.is_focused {
            style = style.add_modifier(Modifier::REVERSED);
        }
    }
    let used = canvas.name(columns.name, y, name_room, &info.filename, style);
    if !priority.is_empty() {
        let ink = if info.priority == Priority::High { Ink::Strong } else { Ink::Faint };
        canvas.text(columns.name + used + 1, y, 1, priority, ink);
    }

    if let (Some(x), Some(total)) = (columns.size, info.total) {
        canvas.right(x + SIZE, y, &format::size(total), Ink::Plain);
    }
    // The reason of a failure needs the space more.
    let shows_progress = report::shows_progress(info) && info.state != DownloadState::Failed;
    if shows_progress {
        if let Some((x, width)) = columns.bar {
            let bar = report::progress(info, info.fraction(), width.into(), look);
            canvas.line(x, y, width, &bar);
        }
        canvas.text(columns.percent, y, PERCENT, &percent(info), Ink::Plain);
    }

    let has_total = info.total.is_some();
    if info.state == DownloadState::Downloading && (has_total || columns.speed.is_some()) {
        if !has_total {
            // Without an end there is no bar, but how much has arrived.
            let x = columns.bar.map_or(columns.percent, |(x, _)| x);
            let room = columns.percent + PERCENT - x;
            let size = format::size(info.downloaded);
            let x = columns.percent + PERCENT - canvas.width(&size).min(room.max(9));
            canvas.text(x, y, 9, &size, Ink::Plain);
        }
        if !marks.is_live {
            return;
        }
        if let Some(x) = columns.speed {
            canvas.right(x + SPEED, y, &info.text.speed, Ink::Plain);
        }
        if let Some(x) = columns.left {
            let left = info.eta_seconds.map(format::duration).unwrap_or_default();
            canvas.right(x + LEFT, y, &left, Ink::Plain);
        }
        return;
    }
    let text = if info.awaits_link { "Click the download in the browser" } else { "" };
    let start = match (shows_progress, columns.bar, columns.speed) {
        (true, _, Some(speed)) => speed,
        (true, _, None) => return,
        (false, Some((bar, _)), _) => bar,
        (false, None, Some(_)) => columns.percent,
        // The symbol has to do.
        (false, None, None) => return,
    };
    let room = columns.end - start;
    if !text.is_empty() {
        canvas.text(start, y, room, text, Ink::Accent);
        return;
    }
    let ink = if info.state == DownloadState::Failed { Ink::Bad } else { Ink::Plain };
    canvas.text(start, y, room, &state_text(info, columns.size.is_some(), room), ink);
}

/// What stands in the columns that only a running download fills.
fn state_text(info: &DownloadInfo, has_size: bool, room: u16) -> String {
    let status = clean(&info.text.status);
    match info.state {
        DownloadState::Completed => {
            let size = if has_size { String::new() } else { format!(" · {}", clean(&info.text.size)) };
            // The file is fine, but something after it went wrong.
            if let Some(error) = &info.error {
                return clean(error);
            }
            match info.verified {
                false => format!("{status}{size}"),
                true if width(&status) + width(&size) + 11 <= room.into() => {
                    format!("{status}{size} · Verified")
                }
                true => format!("Verified{size}"),
            }
        }
        DownloadState::Seeding if info.upload_speed > 0 => format!("{status} · {}", clean(&info.text.upload)),
        _ => status,
    }
}

fn draw_details(app: &mut App, canvas: &mut Canvas<'_>, area: Rect, now: u64) {
    let Some(info) = app.current().cloned() else { return };
    canvas.zone(area, Click::Details);
    let is_focused = app.in_details && app.dialog.is_none();
    let look = canvas.look;
    let mut y = area.y;

    let mut x = area.x;
    if app.in_details_page() {
        let back = look.pick("‹ ", "< ", "< ");
        let used = canvas.text(x, y, 2, back, Ink::Accent);
        canvas.zone(Rect { x, y, width: used, height: 1 }, Click::Press(KeyCode::Esc));
        x += used;
    }
    let mut style = canvas.style(Ink::Strong);
    if is_focused && app.split != Split::None {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let room = area.right() - x;
    canvas.name(x, y, room, &info.filename, style);
    y += 1;

    // The last column is for the scroll bar.
    let page = Page { width: usize::from(area.width - 2), now, look };
    let is_small = area.height < 12;
    let mut status = report::status(&info, page);
    if !is_small && let Some(text) = next_step(&info) {
        status.extend(report::advice(text, page));
    }
    for line in status {
        if y + 3 < area.bottom() {
            canvas.line(area.x, y, area.width, &line);
            y += 1;
        }
    }
    let tabs = app.tabs();
    if tabs.len() > 1 {
        if !is_small {
            y += 1;
        }
        draw_tabs(app, canvas, Rect { y, height: 1, ..area }, &tabs);
        y += 1;
    }
    if !is_small {
        y += 1;
    }
    let body = Rect { y, height: area.bottom().saturating_sub(y), ..area };
    let Some(details) = app.current_details().cloned() else { return };
    match app.tab {
        Tab::Files => {
            let files = details.torrent.map(|torrent| torrent.files).unwrap_or_default();
            if files.is_empty() {
                let text = "The list of files comes from other users. This can take a minute.";
                return draw_message(canvas, body, "No files yet", text);
            }
            app.files.draw(canvas, body, &files, false, is_focused);
        }
        tab => {
            let mut lines = match tab {
                Tab::Peers => report::peers(&details, page),
                _ => {
                    // Even, so that the axis has a middle.
                    let height = (usize::from(body.height) / 5).clamp(2, 5) * 2;
                    let categories = app.settings.as_ref().map(|settings| settings.categories.as_slice());
                    report::overview(&info, &details, categories.unwrap_or_default(), page, height)
                }
            };
            let height = usize::from(body.height);
            app.details_offset = draw_page(canvas, body, &mut lines, app.details_offset, page);
            app.page_height = height;
        }
    }
}

/// What helps with this download, with the key for it.
fn next_step(info: &DownloadInfo) -> Option<&'static str> {
    use crate::advice::Advice;
    Some(match crate::advice::on(info)? {
        Advice::NewLink => {
            "The link has expired. b opens the page for a new one, L takes one that you have. The download then \
             goes on where it was."
        }
        Advice::ClickInBrowser => "Click the download in the browser. It then goes on here.",
        Advice::Login(_) => {
            "'ldm login' saves a name and a password for this server. Then Space tries again."
        }
        Advice::BrowserLogin => "Log in there with the browser and use the button of its extension.",
        Advice::Proxy => "Look at the proxy in the settings. Then Space tries again.",
        Advice::Programs => "The settings have the programs for videos. Then Space tries again.",
        Advice::OtherFolder => "M takes another folder. What has arrived so far is kept.",
        Advice::LookForVideo => "This is a web page. v looks for a video there.",
        Advice::Unpack => "u unpacks it into a folder next to it.",
        Advice::StartNow => "! starts it now, @ changes the time.",
        Advice::TryAgain => return None,
    })
}

fn draw_tabs(app: &App, canvas: &mut Canvas<'_>, line: Rect, tabs: &[Tab]) {
    let torrent = app.current_details().and_then(|details| details.torrent.as_ref());
    let mut x = line.x;
    for &tab in tabs {
        let text = match (tab, torrent) {
            (Tab::Overview, _) => "Overview".into(),
            (Tab::Files, Some(torrent)) => format!("Files {}", torrent.files.len()),
            (Tab::Files, None) => "Files".into(),
            (Tab::Peers, Some(torrent)) => format!("Peers {}", torrent.peers.len()),
            (Tab::Peers, None) => "Peers".into(),
        };
        let mut style = canvas.style(if app.tab == tab { Ink::Strong } else { Ink::Plain });
        if app.tab == tab {
            style = style.add_modifier(Modifier::UNDERLINED);
        }
        let used = canvas.styled(x, line.y, line.right().saturating_sub(x), &text, style);
        canvas.zone(Rect { x, width: used, ..line }, Click::Tab(tab));
        x += used + 3;
    }
}

/// Returns the offset, limited to what is there.
fn draw_page(canvas: &mut Canvas<'_>, area: Rect, lines: &mut [Line], offset: usize, page: Page) -> usize {
    report::cut_lines(lines, page);
    let height = usize::from(area.height);
    let offset = offset.min(lines.len().saturating_sub(height));
    for (y, line) in (area.y..area.bottom()).zip(&lines[offset..]) {
        canvas.line(area.x, y, area.width, line);
    }
    canvas.scrollbar(area, offset, lines.len());
    offset
}

fn draw_statistics(app: &mut App, canvas: &mut Canvas<'_>, area: Rect, now: u64) {
    let Some(stats) = app.stats.clone() else {
        let text = match app.connection {
            Connection::Stopped => "The download engine was stopped. Press r to start it again.",
            Connection::Lost(_) => "The download engine cannot be reached. Press r to try again.",
            _ => "",
        };
        return draw_message(canvas, area, "", text);
    };
    let area = Rect { x: area.x + 1, y: area.y + 1, width: area.width - 2, height: area.height - 1 };
    let is_wide = area.width >= 130;
    let gap = 4;
    let column = if is_wide { (area.width - 2 - gap) / 2 } else { area.width - 2 };
    let page = Page { width: column.min(MAX_PAGE).into(), now, look: canvas.look };
    // Whatever the other sections leave, even so that the axis has a middle.
    let height = if is_wide { area.height.saturating_sub(9) } else { area.height.saturating_sub(17) / 2 };
    let height = usize::from(height / 2 * 2).clamp(4, 12);

    let missing = report::missing(&app.downloads);
    let speed =
        speed_section(&stats, app.settings.as_ref().map_or(0, |settings| settings.speed_limit), page, height);
    let days = days_section(&stats, page, height);
    let totals = report::totals(&stats, page);
    let space = report::free_space(&stats, missing, page);
    let mut lines = if is_wide {
        let left = report::join([speed, totals]);
        let right = report::join([days, space]);
        side_by_side(left, right, page.width + usize::from(gap))
    } else {
        report::join([speed, totals, days, space])
    };
    let whole = Page { width: usize::from(area.width - 2), ..page };
    app.stats_offset = draw_page(canvas, area, &mut lines, app.stats_offset, whole);
    app.page_height = area.height.into();
}

fn draw_settings(app: &mut App, canvas: &mut Canvas<'_>, area: Rect) {
    let Some(settings) = &app.settings else {
        return draw_message(canvas, area, "", "The settings come from the download engine.");
    };
    let inside = Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2).min(MAX_PAGE),
        height: area.height.saturating_sub(1),
    };
    app.page_height = app.options.draw(canvas, inside, settings, app.tools.as_ref());
}

fn draw_programs(app: &App, canvas: &mut Canvas<'_>, screen: Rect) {
    let width = screen.width.min(76);
    let look = canvas.look;
    let page = Page { width: usize::from(width.saturating_sub(4)), now: 0, look };
    let mut lines = match &app.tools {
        None => vec![vec![span("Asking for them…", Ink::Plain)]],
        Some(tools) => {
            let mut lines = tool_lines(tools);
            let text = match (tools.is_ready, tools.progress) {
                (_, Some(progress)) => format!("Getting them, {}", whole_percent(progress)),
                (false, None) if tools.is_supported => format!("{}.", need(tools)),
                (true, None) if tools.download_size > 0 => {
                    format!("There is something new or missing, {}.", format::size(tools.download_size))
                }
                _ => String::new(),
            };
            if !text.is_empty() {
                lines.push(Line::new());
                lines.extend(wrap(&text, page.width).into_iter().map(|line| vec![span(line, Ink::Plain)]));
            }
            lines
        }
    };
    let inside = canvas.frame(centered(screen, width, lines.len() as u16 + 2), "Programs for videos");
    report::cut_lines(&mut lines, page);
    for (y, line) in (inside.y..inside.bottom()).zip(&lines) {
        canvas.line(inside.x, y, inside.width, line);
    }
}

fn speed_section(stats: &ldm_ipc::types::Stats, limit: u64, page: Page, height: usize) -> Vec<Line> {
    let average = |samples: &[u64]| samples.iter().sum::<u64>() / samples.len().max(1) as u64;
    let peak = stats.speed_history.iter().copied().max().unwrap_or(0);
    let mut figures = vec![format!("now {}", format::speed(stats.speed))];
    if peak > 0 {
        figures.push(format!("average {}", format::speed(average(&stats.speed_history))));
        figures.push(format!("highest {}", format::speed(peak)));
    }
    if limit > 0 {
        figures.push(format!("limit {}", format::speed(limit)));
    }
    let mut lines = vec![report::figures("Speed", &figures, page.width)];
    let graph = Graph { samples: &stats.speed_history, limit, now: page.now, ink: Ink::Accent };
    lines.extend(chart::graph(&graph, page.width, height, page.look));
    if stats.upload_history.iter().any(|&speed| speed > 0) {
        lines.push(Line::new());
        lines.push(report::heading("Sent", &format!("now {}", format::speed(stats.upload_speed))));
        let graph = Graph { samples: &stats.upload_history, limit: 0, now: page.now, ink: Ink::Second };
        lines.extend(chart::graph(&graph, page.width, 4, page.look));
    }
    lines
}

fn days_section(stats: &ldm_ipc::types::Stats, page: Page, height: usize) -> Vec<Line> {
    let count = chart::days_that_fit(page.width);
    let days = crate::calendar::days(stats, count, page.now);
    let best = days.iter().max_by_key(|day| day.downloaded).filter(|day| day.downloaded > 0);
    let figures = match best {
        Some(day) => {
            format!("{} on {} {}, the most", format::size(day.downloaded), day.weekday(), day.date())
        }
        None => "nothing yet".into(),
    };
    let mut lines = vec![report::heading(&format!("Last {count} days"), &figures)];
    lines.extend(chart::days(&days, page.width, height, page.look));
    lines
}

fn side_by_side(left: Vec<Line>, right: Vec<Line>, column: usize) -> Vec<Line> {
    let count = left.len().max(right.len());
    let mut right = right.into_iter();
    let mut lines: Vec<Line> = left.into_iter().chain(std::iter::repeat(Line::new())).take(count).collect();
    for line in &mut lines {
        let used: usize = line.iter().map(|span| width(&span.text)).sum();
        if let Some(right) = right.next() {
            line.push(span(" ".repeat(column.saturating_sub(used)), Ink::Plain));
            line.extend(right);
        }
    }
    lines
}

fn draw_dialog(app: &mut App, canvas: &mut Canvas<'_>, screen: Rect) {
    if app.dialog.is_some() {
        // Steps back, but stays readable.
        canvas.restyle(screen, ratatui_core::style::Style::new().add_modifier(Modifier::DIM));
        canvas.zone(screen, Click::Nothing);
    }
    match &mut app.dialog {
        None => {}
        Some(Dialog::Add(form)) => form.draw(canvas, screen),
        Some(Dialog::Confirm(confirm)) => draw_confirm(canvas, screen, confirm),
        Some(Dialog::Ask(ask)) => ask.draw(canvas, screen),
        Some(Dialog::Menu(menu)) => menu.draw(canvas, screen),
        Some(Dialog::Page(page)) => page.draw(canvas, screen),
        Some(Dialog::Programs) => draw_programs(app, canvas, screen),
        Some(Dialog::Help { offset }) => {
            let width = screen.width.min(76);
            let page = Page { width: usize::from(width - 6), now: 0, look: canvas.look };
            let mut lines = help(page);
            let inside = canvas.frame(centered(screen, width, lines.len() as u16 + 2), "Keys");
            *offset = draw_page(canvas, inside, &mut lines, *offset, page);
            app.page_height = inside.height.into();
        }
    }
}

pub fn centered(screen: Rect, width: u16, height: u16) -> Rect {
    let (width, height) = (width.min(screen.width), height.min(screen.height));
    Rect {
        x: screen.x + (screen.width - width) / 2,
        y: screen.y + (screen.height - height) / 2,
        width,
        height,
    }
}

fn draw_confirm(canvas: &mut Canvas<'_>, screen: Rect, confirm: &Confirm) {
    let width = screen.width.saturating_sub(4).min(64);
    let lines = wrap(&confirm.text, usize::from(width.saturating_sub(4)));
    let shown = (lines.len() as u16).min(screen.height.saturating_sub(5));
    let inside = canvas.frame(centered(screen, width, shown + 5), confirm.title);
    for (y, line) in (inside.y + 1..).zip(lines.iter().take(shown.into())) {
        canvas.text(inside.x, y, inside.width, line, Ink::Plain);
    }
    let y = inside.bottom() - 1;
    let mut x = inside.x;
    for (index, choice) in confirm.choices.iter().enumerate() {
        let mut style = canvas.style(Ink::Strong);
        if index == confirm.selected {
            style = style.add_modifier(Modifier::REVERSED);
        }
        let label = format!("[ {} ]", choice.label);
        let used = canvas.styled(x, y, inside.right().saturating_sub(x), &label, style);
        canvas.zone(Rect { x, y, width: used, height: 1 }, Click::Choice(index));
        x += used + 2;
    }
}

const KEYS: &[(&str, &[(&str, &str)])] = &[
    (
        "Downloads",
        &[
            ("m", "Menu with everything that is possible here"),
            ("a", "Add links, videos or torrents. Pasting a link works, too"),
            ("p", "Choose from all links on a web page"),
            ("Space", "Pause or resume, or try a failed one again"),
            ("d", "Remove from the list"),
            ("x", "Cancel, which deletes the partial data"),
            ("n  M", "Rename, or move to another folder"),
            ("o  O", "Open the file, or its folder"),
            ("u", "Unpack an archive, or open what was unpacked"),
            ("v", "Look for a video, if a web page was downloaded"),
            ("b  L", "When a link has expired: get a new one in the browser, or enter it"),
            ("y", "Copy the link"),
            ("c", "Clear the finished ones from the list"),
        ],
    ),
    (
        "Order and speed",
        &[
            ("+  -", "Higher or lower priority"),
            ("<  >", "Earlier or later among those that wait"),
            ("@  !", "Start at a certain time, or now"),
            ("l", "Limit the speed"),
            ("S", "Slow mode for all"),
            ("P  R", "Pause or resume all"),
            ("w", "Sleep or shut down when everything is done"),
        ],
    ),
    (
        "Moving around",
        &[
            ("↑ ↓  j k", "Move. Page Up, Page Down, Home and End work, too"),
            ("Enter  Tab", "Go to the details, Esc goes back"),
            ("← →", "Overview, files and peers of a torrent"),
            ("/", "Search by name"),
            ("f  t", "Show all, active or finished ones; only one type"),
            ("s  ,", "Statistics, settings"),
        ],
    ),
    (
        "Program",
        &[
            ("q  Ctrl+C", "Quit. Downloads go on"),
            ("Ctrl+Z", "Back to the shell, fg returns"),
            ("Ctrl+L", "Draw everything again"),
            ("Mouse", "Click and scroll. With Shift, most terminals select text"),
        ],
    ),
];

fn help(page: Page) -> Vec<Line> {
    let mut sections = Vec::new();
    for (title, keys) in KEYS {
        let mut section = vec![report::heading(title, "")];
        for (key, text) in *keys {
            let key = match page.look.glyphs {
                crate::look::Glyphs::Unicode => (*key).to_owned(),
                _ => key.replace("↑ ↓", "Arrows").replace("← →", "Arrows"),
            };
            for (index, text) in wrap(text, page.width.saturating_sub(13)).into_iter().enumerate() {
                let key = if index == 0 { key.as_str() } else { "" };
                section.push(vec![span(format!("{key:<13}"), Ink::Strong), span(text, Ink::Plain)]);
            }
        }
        sections.push(section);
    }
    let program = format!("ldm {}. 'ldm --help' lists the commands.", env!("CARGO_PKG_VERSION"));
    sections.push(vec![vec![span(program, Ink::Faint)]]);
    report::join(sections)
}

/// The most important first. Those that do not fit are left out.
fn hints(app: &App) -> Vec<Hint> {
    use KeyCode::{Char, Enter, Esc, Tab as TabKey};

    match &app.dialog {
        Some(Dialog::Add(form)) => {
            return form.hints().into_iter().map(|(key, label, press)| hint(key, label, press)).collect();
        }
        Some(Dialog::Confirm(confirm)) => {
            let name = |key: char| match key {
                'y' => "y",
                'f' => "f",
                _ => "n",
            };
            let choices = confirm.choices.iter();
            return choices.map(|choice| hint(name(choice.key), choice.label, Char(choice.key))).collect();
        }
        Some(Dialog::Ask(ask)) => {
            return vec![hint("Enter", ask.action(), Enter), hint("Esc", "Cancel", Esc)];
        }
        Some(Dialog::Menu(_)) => return vec![hint("Enter", "Choose", Enter), hint("Esc", "Close", Esc)],
        Some(Dialog::Page(page)) => {
            return page.hints().into_iter().map(|(key, label, press)| hint(key, label, press)).collect();
        }
        Some(Dialog::Programs) => {
            let mut hints = Vec::new();
            if let Some(tools) = app.tools.as_ref().filter(|tools| tools.is_supported) {
                if tools.progress.is_none() && tools.download_size > 0 {
                    hints.push(hint("Enter", "Get them", Enter));
                }
                let has_own = tools.tools.iter().any(|tool| tool.origin == ToolOrigin::Own);
                if has_own || tools.progress.is_some() {
                    hints.push(hint("d", "Delete", Char('d')));
                }
            }
            hints.push(hint("Esc", "Close", Esc));
            return hints;
        }
        Some(Dialog::Help { .. }) => return vec![hint("Esc", "Close", Esc)],
        None => {}
    }
    if app.is_searching {
        return vec![hint("Enter", "Keep", Enter), hint("Esc", "End the search", Esc)];
    }
    match app.connection {
        Connection::Lost(_) => return vec![hint("r", "Try again", Char('r'))],
        Connection::Stopped => return vec![hint("r", "Start again", Char('r'))],
        _ => {}
    }
    let mut hints = Vec::new();
    if app.view == View::Statistics {
        hints.push(hint("s", "Downloads", Char('s')));
    } else if app.view == View::Settings {
        hints.push(hint("Enter", "Change", Enter));
        hints.push(hint("Esc", "Downloads", Esc));
    } else if let Some(info) = app.current() {
        if app.in_details {
            hints.push(hint("Esc", "Back", Esc));
            if app.tabs().len() > 1 {
                hints.push(hint("← →", "Section", KeyCode::Right));
            }
        } else {
            hints.push(match app.split {
                Split::None => hint("Enter", "Details", Enter),
                _ => hint("Tab", "Details", TabKey),
            });
        }
        if app.in_details && app.tab == Tab::Files {
            hints.push(hint("Space", "Choose", Char(' ')));
            hints.push(hint("*", "All or none", Char('*')));
        } else {
            // What helps comes first, unless it is on its way anyway.
            let remedy = remedy(info).map(|(key, label)| match key {
                'b' => hint("b", label, Char('b')),
                'u' => hint("u", label, Char('u')),
                'v' => hint("v", label, Char('v')),
                'M' => hint("M", label, Char('M')),
                ',' => hint(",", label, Char(',')),
                _ => hint("!", label, Char('!')),
            });
            hints.extend(remedy);
            match main_action(info) {
                Some(label) => hints.push(hint("Space", label, Char(' '))),
                None => hints.push(hint("o", "Open", Char('o'))),
            }
        }
        hints.push(hint("m", "Menu", Char('m')));
        hints.push(hint("a", "Add", Char('a')));
        hints.push(hint("d", "Remove", Char('d')));
        if is_unfinished(info) {
            hints.push(hint("+", "Higher", Char('+')));
            hints.push(hint("-", "Lower priority", Char('-')));
            hints.push(hint("l", "Limit", Char('l')));
        }
        hints.push(hint("/", "Search", Char('/')));
        hints.push(hint("f", "Filter", Char('f')));
        hints.push(hint("s", "Statistics", Char('s')));
    } else {
        hints.push(hint("a", "Add", Char('a')));
        hints.push(hint("s", "Statistics", Char('s')));
    }
    hints
}

fn draw_bottom(app: &App, canvas: &mut Canvas<'_>, line: Rect) {
    if let Some(notice) = &app.notice {
        let (symbol, ink) = match notice.is_error {
            true => (canvas.look.pick("✗ ", "! ", "! "), Ink::Bad),
            false => ("", Ink::Plain),
        };
        let used = canvas.text(1, line.y, 2, symbol, ink);
        canvas.text(1 + used, line.y, line.width - 2 - used, &notice.text, Ink::Strong);
        return;
    }
    let is_free = app.dialog.is_none() && !app.is_searching;
    let always = [hint("?", "Help", KeyCode::Char('?')), hint("q", "Quit", KeyCode::Char('q'))];
    let always: &[Hint] = if is_free { &always } else { &[] };
    let key_text = |canvas: &Canvas<'_>, hint: &Hint| match canvas.look.glyphs {
        crate::look::Glyphs::Unicode => hint.key,
        _ if hint.key == "← →" => "Arrows",
        _ => hint.key,
    };
    let length =
        |canvas: &Canvas<'_>, hint: &Hint| (width(key_text(canvas, hint)) + 1 + hint.label.len() + 2) as u16;
    let reserved: u16 = always.iter().map(|hint| length(canvas, hint)).sum();
    // The last one needs no gap behind it.
    let mut left = (line.width + 1).saturating_sub(reserved);
    let mut shown = hints(app);
    shown.retain(|hint| {
        let fits = length(canvas, hint) <= left;
        // Nothing less important in place of what does not fit.
        left = if fits { left - length(canvas, hint) } else { 0 };
        fits
    });
    let mut x = line.x + 1;
    for hint in shown.iter().chain(always) {
        let start = x;
        x += canvas.text(x, line.y, line.right() - x, key_text(canvas, hint), Ink::Strong) + 1;
        x += canvas.text(x, line.y, line.right().saturating_sub(x), hint.label, Ink::Plain);
        canvas.zone(Rect { x: start, width: x - start, ..line }, Click::Press(hint.press));
        x += 2;
    }
}
