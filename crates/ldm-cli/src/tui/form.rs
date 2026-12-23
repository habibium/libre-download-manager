//! The form that adds downloads, and the choice of files for a torrent.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ldm_ipc::types::{AddRequest, Priority, Settings, TorrentPreview, format};
use ratatui_core::layout::{Position, Rect};
use ratatui_core::style::Modifier;

use super::app::Click;
use super::canvas::Canvas;
use super::files::{self, FileList, scrolled};
use super::input::Input;
use crate::add::with_source;
use crate::look::Ink;
use crate::output::{clean, priority_name, wrap};
use crate::torrent::{self, Source, is_torrent_link};

const LABEL: u16 = 14;
const LINK_LINES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Links,
    Folder,
    Name,
    Priority,
    More,
    Connections,
    Limit,
    Checksum,
    Mirrors,
    Paused,
    Add,
    Cancel,
}

#[derive(Debug)]
pub enum Stage {
    Form,
    Files(Box<Choice>),
}

/// Which files of a torrent.
#[derive(Debug)]
pub struct Choice {
    pub request: AddRequest,
    /// Tells its answer from that of an earlier question.
    pub number: u64,
    pub answer: Option<Result<TorrentPreview, String>>,
    list: FileList,
}

#[derive(Debug)]
pub struct AddForm {
    pub links: Input,
    folder: Input,
    name: Input,
    priority: Priority,
    more: bool,
    connections: Input,
    limit: Input,
    checksum: Input,
    mirrors: Input,
    paused: bool,
    pub focus: Field,
    pub error: Option<String>,
    pub is_busy: bool,
    pub stage: Stage,
    defaults: (String, String),
    offset: usize,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    Add(Vec<AddRequest>),
    Inspect(Source),
}

/// `~` instead of the home directory.
fn display(path: &std::path::Path) -> String {
    match std::env::home_dir().and_then(|home| path.strip_prefix(home).ok().map(PathBuf::from)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

fn expand(text: &str) -> PathBuf {
    match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(std::path::is_separator) => {
            let rest = rest.trim_start_matches(std::path::is_separator);
            std::env::home_dir().map_or_else(|| text.into(), |home| home.join(rest))
        }
        _ => text.into(),
    }
}

/// One link per line. Several in one line are taken apart, because links hold no spaces.
fn lines(text: &str) -> Vec<String> {
    let is_link = |word: &str| word.contains("://") || torrent::is_magnet(word);
    let mut links: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let parts = if words.iter().all(|word| is_link(word)) { words } else { vec![line] };
        for part in parts {
            if !links.iter().any(|link| link == part) {
                links.push(part.to_owned());
            }
        }
    }
    links
}

/// Links that stand in any text, such as a pasted one.
pub fn find_links(text: &str) -> Vec<String> {
    let is_link = |word: &&str| {
        let lower = word.get(..8).unwrap_or(word).to_ascii_lowercase();
        lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("magnet:")
    };
    lines(&text.split_whitespace().filter(is_link).collect::<Vec<_>>().join("\n"))
}

impl AddForm {
    pub fn new(settings: &Settings, links: &[String]) -> Self {
        let defaults = (display(&settings.download_dir), settings.connections.to_string());
        Self {
            links: Input::multiline(&links.join("\n")),
            folder: Input::new(&defaults.0),
            name: Input::default(),
            priority: Priority::Normal,
            more: false,
            connections: Input::new(&defaults.1),
            limit: Input::default(),
            checksum: Input::default(),
            mirrors: Input::default(),
            paused: false,
            focus: Field::Links,
            error: None,
            is_busy: false,
            stage: Stage::Form,
            defaults,
            offset: 0,
        }
    }

    /// Appends to what is already there.
    pub fn add_links(&mut self, links: &[String]) {
        let mut all = lines(&self.links.text);
        all.extend(links.iter().filter(|link| !all.contains(link)).cloned().collect::<Vec<_>>());
        self.links.set(&all.join("\n"));
        self.error = None;
    }

    fn fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Links, Field::Folder];
        // One name cannot fit several files.
        let is_single = lines(&self.links.text).len() <= 1;
        if is_single {
            fields.push(Field::Name);
        }
        fields.extend([Field::Priority, Field::More]);
        if self.more {
            fields.extend([Field::Connections, Field::Limit]);
            if is_single {
                fields.extend([Field::Checksum, Field::Mirrors]);
            }
            fields.push(Field::Paused);
        }
        fields.extend([Field::Add, Field::Cancel]);
        fields
    }

    fn input(&mut self) -> Option<&mut Input> {
        match self.focus {
            Field::Links => Some(&mut self.links),
            Field::Folder => Some(&mut self.folder),
            Field::Name => Some(&mut self.name),
            Field::Connections => Some(&mut self.connections),
            Field::Limit => Some(&mut self.limit),
            Field::Checksum => Some(&mut self.checksum),
            Field::Mirrors => Some(&mut self.mirrors),
            Field::Priority | Field::More | Field::Paused | Field::Add | Field::Cancel => None,
        }
    }

    fn step(&mut self, forward: bool) {
        let fields = self.fields();
        let at = fields.iter().position(|field| *field == self.focus).unwrap_or(0);
        let next = if forward { at + 1 } else { at + fields.len() - 1 };
        self.focus = fields[next % fields.len()];
    }

    pub fn paste(&mut self, text: &str) {
        if self.is_busy || matches!(self.stage, Stage::Files(_)) {
            return;
        }
        self.error = None;
        if self.input().is_none() {
            self.focus = Field::Links;
        }
        let links = find_links(text);
        // Goes to its own lines, whatever is there already.
        if self.focus == Field::Links && !links.is_empty() {
            return self.add_links(&links);
        }
        if let Some(input) = self.input() {
            input.insert(text.trim_end_matches(['\r', '\n']));
        }
    }

    pub fn click(&mut self, field: Field) -> Outcome {
        if self.is_busy {
            return Outcome::Stay;
        }
        self.focus = field;
        match field {
            Field::More | Field::Paused | Field::Add | Field::Cancel => self.activate(),
            Field::Priority => {
                self.change_priority(true);
                Outcome::Stay
            }
            _ => Outcome::Stay,
        }
    }

    pub fn click_file(&mut self, index: usize) {
        if let Stage::Files(choice) = &mut self.stage
            && let Some(Ok(preview)) = &mut choice.answer
        {
            choice.list.cursor = index;
            choice.list.toggle(&mut preview.files);
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        if self.is_busy {
            return if key.code == KeyCode::Esc { Outcome::Close } else { Outcome::Stay };
        }
        if matches!(self.stage, Stage::Files(_)) {
            return self.key_in_files(key);
        }
        self.error = None;
        if self.input().is_some_and(|input| input.key(key)) {
            return Outcome::Stay;
        }
        match key.code {
            KeyCode::Esc => return Outcome::Close,
            KeyCode::Enter if matches!(self.focus, Field::More | Field::Cancel) => return self.activate(),
            KeyCode::Enter => return self.submit(),
            KeyCode::Char('s') if key.modifiers == KeyModifiers::CONTROL => return self.submit(),
            KeyCode::Tab | KeyCode::Down => self.step(true),
            KeyCode::BackTab | KeyCode::Up => self.step(false),
            KeyCode::Char(' ') => return self.activate(),
            KeyCode::Left | KeyCode::Right if matches!(self.focus, Field::Add | Field::Cancel) => {
                self.focus = if self.focus == Field::Add { Field::Cancel } else { Field::Add };
            }
            KeyCode::Right | KeyCode::Char('+') if self.focus == Field::Priority => {
                self.change_priority(true)
            }
            KeyCode::Left | KeyCode::Char('-') if self.focus == Field::Priority => {
                self.change_priority(false)
            }
            _ => {}
        }
        Outcome::Stay
    }

    fn activate(&mut self) -> Outcome {
        match self.focus {
            Field::More => self.more = !self.more,
            Field::Paused => self.paused = !self.paused,
            Field::Priority => self.change_priority(true),
            Field::Add => return self.submit(),
            Field::Cancel => return Outcome::Close,
            _ => {}
        }
        Outcome::Stay
    }

    fn change_priority(&mut self, up: bool) {
        self.priority = match (self.priority, up) {
            (Priority::Low, true) | (Priority::High, false) => Priority::Normal,
            (Priority::Normal, true) | (Priority::Low, false) => Priority::High,
            (Priority::High, true) | (Priority::Normal, false) => Priority::Low,
        };
    }

    fn key_in_files(&mut self, key: KeyEvent) -> Outcome {
        let Stage::Files(choice) = &mut self.stage else { return Outcome::Stay };
        if key.code == KeyCode::Esc {
            self.stage = Stage::Form;
            return Outcome::Stay;
        }
        let files = match &mut choice.answer {
            Some(Ok(preview)) => &mut preview.files,
            _ if key.code == KeyCode::Enter => return Outcome::Add(vec![choice.request.clone()]),
            _ => return Outcome::Stay,
        };
        self.error = None;
        if choice.list.key(key, torrent::tree(files).len()) {
            return Outcome::Stay;
        }
        match key.code {
            KeyCode::Char(' ') => choice.list.toggle(files),
            KeyCode::Char('*') => files::toggle_all(files),
            KeyCode::Enter => {
                let chosen = files::chosen(files);
                if chosen.is_empty() && !files.is_empty() {
                    self.error = Some("Choose at least one file.".into());
                    return Outcome::Stay;
                }
                let all = chosen.len() == files.len();
                let request = AddRequest { files: (!all).then_some(chosen), ..choice.request.clone() };
                return Outcome::Add(vec![request]);
            }
            _ => {}
        }
        Outcome::Stay
    }

    pub fn inspected(&mut self, number: u64, answer: Result<TorrentPreview, String>) {
        if let Stage::Files(choice) = &mut self.stage
            && choice.number == number
        {
            choice.answer = Some(answer.map(|mut preview| {
                preview.files.iter_mut().for_each(|file| file.selected = true);
                preview
            }));
        }
    }

    fn refuse(&mut self, field: Field, message: impl Into<String>) -> Outcome {
        self.error = Some(message.into());
        self.focus = field;
        if !self.fields().contains(&field) {
            self.more = true;
        }
        Outcome::Stay
    }

    fn submit(&mut self) -> Outcome {
        let links = lines(&self.links.text);
        if links.is_empty() {
            return self.refuse(Field::Links, "Type or paste a link first.");
        }
        let is_single = links.len() == 1;
        let text = |input: &Input| Some(input.text.trim().to_owned()).filter(|text| !text.is_empty());
        let mut request = AddRequest {
            directory: text(&self.folder)
                .filter(|folder| *folder != self.defaults.0)
                .map(|folder| expand(&folder)),
            filename: text(&self.name).filter(|_| is_single),
            priority: self.priority,
            start_paused: self.paused,
            ..AddRequest::default()
        };
        if let Some(folder) = &request.directory
            && !folder.is_absolute()
        {
            return self.refuse(Field::Folder, "The folder has to start with / or ~.");
        }
        if let Some(number) = text(&self.connections).filter(|number| *number != self.defaults.1) {
            match number.parse() {
                Ok(number) if (1..=Settings::MAX_CONNECTIONS).contains(&number) => {
                    request.connections = Some(number);
                }
                _ => {
                    let message = format!("Connections go from 1 to {}.", Settings::MAX_CONNECTIONS);
                    return self.refuse(Field::Connections, message);
                }
            }
        }
        if let Some(limit) = text(&self.limit) {
            match format::parse_speed(&limit) {
                Some(limit) => request.speed_limit = limit,
                None => return self.refuse(Field::Limit, "Type a speed such as 500k or 1.5M."),
            }
        }
        if is_single {
            if let Some(sum) = text(&self.checksum) {
                match torrent::checksum(&sum) {
                    Ok(sum) => request.checksum = Some(sum),
                    Err(message) => return self.refuse(Field::Checksum, message),
                }
            }
            request.mirrors = self.mirrors.text.split_whitespace().map(str::to_owned).collect();
        }

        let mut requests = Vec::new();
        for link in &links {
            match torrent::source(link) {
                Ok(source) => requests.push(with_source(request.clone(), source)),
                Err(message) => return self.refuse(Field::Links, message),
            }
        }
        let is_torrent = requests[0].torrent.is_some() || is_torrent_link(&requests[0].url);
        if is_single && is_torrent {
            let request = requests.remove(0);
            let source = match &request.torrent {
                Some(content) => Source::Torrent(content.clone()),
                None => Source::Link(request.url.clone()),
            };
            // The caller fills in the number.
            let choice = Choice { request, number: 0, answer: None, list: FileList::default() };
            self.stage = Stage::Files(Box::new(choice));
            return Outcome::Inspect(source);
        }
        Outcome::Add(requests)
    }

    pub fn hints(&self) -> Vec<(&'static str, &'static str, KeyCode)> {
        match &self.stage {
            _ if self.is_busy => vec![("Esc", "Stop adding", KeyCode::Esc)],
            Stage::Files(choice) => match &choice.answer {
                Some(Ok(_)) => vec![
                    ("Space", "Choose", KeyCode::Char(' ')),
                    ("*", "All or none", KeyCode::Char('*')),
                    ("Enter", "Add", KeyCode::Enter),
                    ("Esc", "Back", KeyCode::Esc),
                ],
                Some(Err(_)) => {
                    vec![("Enter", "Add all of it", KeyCode::Enter), ("Esc", "Back", KeyCode::Esc)]
                }
                None => {
                    vec![("Enter", "Add without choosing", KeyCode::Enter), ("Esc", "Back", KeyCode::Esc)]
                }
            },
            Stage::Form => {
                let mut hints = vec![match self.focus {
                    Field::More => ("Enter", if self.more { "Close" } else { "Open" }, KeyCode::Enter),
                    Field::Cancel => ("Enter", "Cancel", KeyCode::Enter),
                    _ => ("Enter", "Add", KeyCode::Enter),
                }];
                match self.focus {
                    Field::Paused => hints.push(("Space", "Switch", KeyCode::Char(' '))),
                    Field::Priority => hints.push(("← →", "Change", KeyCode::Right)),
                    _ => {}
                }
                hints.push(("Tab", "Next field", KeyCode::Tab));
                if self.focus == Field::Links {
                    hints.push(("Alt+Enter", "New line", KeyCode::Char('\n')));
                }
                hints.push(("Esc", "Cancel", KeyCode::Esc));
                hints
            }
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas<'_>, screen: Rect) {
        let width = screen.width.saturating_sub(4).min(84);
        let rows = match &self.stage {
            Stage::Files(choice) => match &choice.answer {
                Some(Ok(preview)) => torrent::tree(&preview.files).len() as u16 + 5,
                _ => 0,
            },
            Stage::Form => {
                self.rows(width.saturating_sub(4)).iter().map(|(_, height)| *height as u16).sum::<u16>() + 4
            }
        };
        let height = rows.max(if matches!(self.stage, Stage::Files(_)) { 8 } else { 12 }).min(screen.height);
        let area = Rect {
            x: screen.x + (screen.width - width) / 2,
            y: screen.y + (screen.height - height) / 2,
            width,
            height,
        };
        canvas.zone(screen, Click::Nothing);
        if matches!(self.stage, Stage::Files(_)) {
            let inside = canvas.frame(area, "Choose files");
            self.draw_files(canvas, inside);
        } else {
            let inside = canvas.frame(area, "Add download");
            self.draw_form(canvas, inside);
        }
    }

    /// Each field with its height.
    fn rows(&self, width: u16) -> Vec<(Field, usize)> {
        let room = usize::from(width.saturating_sub(LABEL));
        let height = |field: Field| match field {
            Field::Links => self.links.layout(room).0.len().clamp(1, LINK_LINES) + 1,
            Field::More => 2,
            _ => 1,
        };
        let fields = self.fields().into_iter().filter(|field| *field != Field::Cancel);
        fields.map(|field| (field, height(field))).collect()
    }

    fn draw_form(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        // The last line holds the buttons, those above it an error.
        let error: Vec<String> = match &self.error {
            Some(error) => {
                let lines =
                    error.lines().flat_map(|line| wrap(&clean(line), area.width.saturating_sub(2).into()));
                lines.take(usize::from(area.height.saturating_sub(3)).min(5)).collect()
            }
            None => Vec::new(),
        };
        let bottom = area.bottom() - 1;
        let error_top = bottom - (error.len() as u16).min(bottom - area.y);
        for (index, line) in error.iter().enumerate() {
            let y = error_top + index as u16;
            if index == 0 {
                canvas.text(area.x, y, 1, canvas.look.pick("✗", "!", "!"), Ink::Bad);
            }
            canvas.text(area.x + 2, y, area.width.saturating_sub(2), line, Ink::Strong);
        }
        self.draw_buttons(canvas, Rect { y: bottom, height: 1, ..area });

        let room = usize::from(error_top.saturating_sub(area.y));
        let rows: Vec<(Field, usize)> =
            self.rows(area.width).into_iter().filter(|(field, _)| *field != Field::Add).collect();
        let total: usize = rows.iter().map(|(_, height)| height).sum();
        let mut top = 0;
        let mut offset = self.offset.min(total.saturating_sub(room));
        for (field, height) in &rows {
            if *field == self.focus {
                // The empty line below the links may stay hidden.
                let height = if *field == Field::Links { height - 1 } else { *height };
                offset = scrolled(offset, top + height - 1, room, total).min(top);
            }
            top += height;
        }
        self.offset = offset;

        let mut line = 0;
        for (field, height) in rows {
            for part in 0..height {
                if let Some(row) = line_in(line + part, offset, room) {
                    self.draw_field(
                        canvas,
                        field,
                        part,
                        height,
                        Rect { y: area.y + row as u16, height: 1, ..area },
                    );
                }
            }
            line += height;
        }
    }

    fn draw_buttons(&self, canvas: &mut Canvas<'_>, line: Rect) {
        if self.is_busy {
            canvas.text(line.x, line.y, line.width, "Adding…", Ink::Accent);
            return;
        }
        let mut x = line.x;
        for (field, label) in [(Field::Add, "[ Add ]"), (Field::Cancel, "[ Cancel ]")] {
            let mut style = canvas.style(Ink::Strong);
            if self.focus == field {
                style = style.add_modifier(Modifier::REVERSED);
            }
            let used = canvas.styled(x, line.y, line.right().saturating_sub(x), label, style);
            canvas.zone(Rect { x, width: used, ..line }, Click::Field(field));
            x += used + 2;
        }
    }

    fn draw_field(&self, canvas: &mut Canvas<'_>, field: Field, part: usize, height: usize, line: Rect) {
        let look = canvas.look;
        let is_focused = self.focus == field;
        let is_gap = matches!(field, Field::Links) && part + 1 == height;
        if is_gap || (field == Field::More && part == 0) {
            return;
        }
        canvas.zone(line, Click::Field(field));
        let label = match field {
            Field::Links => "Links",
            Field::Folder => "Folder",
            Field::Name => "File name",
            Field::Priority => "Priority",
            Field::Connections => "Connections",
            Field::Limit => "Speed limit",
            Field::Checksum => "Checksum",
            Field::Mirrors => "Mirrors",
            Field::More | Field::Paused | Field::Add | Field::Cancel => "",
        };
        let ink = if is_focused { Ink::Strong } else { Ink::Plain };
        if part == 0 {
            canvas.text(line.x, line.y, LABEL - 1, label, ink);
        }
        let (x, room) = (line.x + LABEL, line.width.saturating_sub(LABEL));
        let (input, hint) = match field {
            Field::Links => (&self.links, "Type or paste, one per line"),
            Field::Folder => (&self.folder, ""),
            Field::Name => (&self.name, "As the server names it"),
            Field::Connections => (&self.connections, ""),
            Field::Limit => (&self.limit, "None. Such as 500k or 1.5M"),
            Field::Checksum => (&self.checksum, "To check the finished file"),
            Field::Mirrors => (&self.mirrors, "Other links to this file"),
            Field::Priority => {
                let text = match look.glyphs {
                    crate::look::Glyphs::Unicode => format!("‹ {} ›", priority_name(self.priority)),
                    _ => format!("< {} >", priority_name(self.priority)),
                };
                canvas.text(x, line.y, room, &text, ink);
                return;
            }
            Field::More => {
                let arrow =
                    if self.more { look.pick("▾", "▼", "-") } else { look.pick("▸", "►", "+") };
                canvas.text(line.x, line.y, line.width, &format!("{arrow} More options"), ink);
                return;
            }
            Field::Paused => {
                let mark = if self.paused { "[x]" } else { "[ ]" };
                canvas.text(x, line.y, room, &format!("{mark} Start paused"), ink);
                return;
            }
            Field::Add | Field::Cancel => return,
        };
        let underlined = canvas.style(Ink::Plain).add_modifier(Modifier::UNDERLINED);
        canvas.styled(x, line.y, room, &" ".repeat(room.into()), underlined);
        if input.text.is_empty() {
            let faint = canvas.style(Ink::Faint).add_modifier(Modifier::UNDERLINED);
            canvas.styled(x, line.y, room, hint, faint);
        }
        let (text, cursor) = if field == Field::Links {
            let (lines, (row, column)) = input.layout(room.into());
            let first = scrolled(lines.len().saturating_sub(LINK_LINES), row, height - 1, lines.len());
            let cursor = (row == first + part).then_some(column);
            (lines.get(first + part).copied().unwrap_or_default(), cursor)
        } else {
            let (text, column) = input.window(room.into());
            (text, Some(column))
        };
        // Never a mark for a cut: the text goes on behind the edge.
        let end = crate::output::prefix(text, room.into());
        canvas.styled(x, line.y, room, &text[..end], underlined);
        if let Some(column) = cursor.filter(|_| is_focused && !self.is_busy) {
            canvas.cursor = Some(Position::new(x + column as u16, line.y));
        }
    }

    fn draw_files(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        let Stage::Files(choice) = &mut self.stage else { return };
        let bottom = area.bottom() - 1;
        let say = |canvas: &mut Canvas<'_>, from: u16, text: &str, ink: Ink| {
            let lines = wrap(text, area.width.into());
            for (y, line) in (from..bottom).zip(&lines) {
                canvas.text(area.x, y, area.width, line, ink);
            }
            from + lines.len() as u16
        };
        match &mut choice.answer {
            None => {
                let text = "Fetching the list of files. For a magnet link, other users have to send it, which can take a minute.";
                say(canvas, area.y + 1, text, Ink::Plain);
            }
            Some(Err(message)) => {
                let y = say(canvas, area.y + 1, "The list of files cannot be shown", Ink::Strong);
                say(canvas, y, &clean(message), Ink::Plain);
            }
            Some(Ok(preview)) => {
                let files = &preview.files;
                let chosen: Vec<_> = files.iter().filter(|file| file.selected).collect();
                let size = chosen.iter().map(|file| file.size).sum();
                let count = format!("{} of {} files, {}", chosen.len(), files.len(), format::size(size));
                canvas.text(area.x, area.y, area.width, &preview.name, Ink::Strong);
                let list = Rect { y: area.y + 1, height: area.height.saturating_sub(3), ..area };
                choice.list.draw(canvas, list, files, true, true);
                match &self.error {
                    Some(error) => canvas.text(area.x, bottom, area.width, error, Ink::Bad),
                    None => canvas.text(area.x, bottom, area.width, &count, Ink::Plain),
                };
            }
        }
        if self.is_busy {
            canvas.text(area.x, bottom, area.width, "Adding…              ", Ink::Accent);
        }
    }
}

fn line_in(line: usize, offset: usize, room: usize) -> Option<usize> {
    line.checked_sub(offset).filter(|&row| row < room)
}

/// Names the links only if there is more than one it could be about.
pub fn describe_failures(total: usize, failures: &[(String, String)]) -> String {
    const SHOWN: usize = 3;
    if total == 1 {
        return failures[0].1.clone();
    }
    let mut lines = vec![format!("{} of {total} links could not be added:", failures.len())];
    lines.extend(failures.iter().take(SHOWN).map(|(link, message)| format!("{link}: {message}")));
    if failures.len() > SHOWN {
        lines.push(format!("… and {} more", failures.len() - SHOWN));
    }
    lines.join("\n")
}
