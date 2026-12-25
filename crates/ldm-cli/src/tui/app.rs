//! What is shown and how it changes. Knows neither the terminal nor the engine: orders for them
//! collect in `orders`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ldm_ipc::types::{
    AddRequest, DownloadDetails, DownloadId, DownloadInfo, DownloadState, EngineEvent, Kind, Priority,
    Settings, Snapshot, Stats, TorrentPreview, format,
};
use ratatui_core::layout::{Position, Rect};

use super::files::{self, FileList};
use super::form::{AddForm, Field, Outcome, Stage, describe_failures, find_links};
use super::input::Input;
use crate::look::Look;
use crate::output::{clean, priority_name};
use crate::torrent::{Source, tree};

const VIEW_INTERVAL: Duration = Duration::from_secs(1);
const NOTICE_TIME: Duration = Duration::from_secs(6);
/// Fewer events at once are somebody who types fast.
const PASTED: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub enum Connection {
    Starting,
    Connected,
    /// Trying again by itself. The text is fit for the user.
    Lost(String),
    /// On purpose, for example by `ldm stop`.
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Downloads,
    Statistics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Active,
    Finished,
}

impl Filter {
    pub const ALL: [Self; 3] = [Self::All, Self::Active, Self::Finished];

    pub fn accepts(self, state: DownloadState) -> bool {
        match self {
            Self::All => true,
            Self::Active => !state.is_finished(),
            Self::Finished => state.is_finished(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Files,
    Peers,
}

/// How list and details share the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    /// One at a time.
    None,
    Side,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    /// Swallows the click.
    Nothing,
    Press(KeyCode),
    View(View),
    Filter(Filter),
    Row(DownloadId),
    Details,
    Tab(Tab),
    File(usize),
    Field(Field),
    Choice(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Pause(DownloadId),
    Resume(DownloadId),
    Cancel(DownloadId),
    Remove { id: DownloadId, delete_file: bool },
    SetPriority(DownloadId, Priority),
    SetLimit(DownloadId, u64),
    SelectFiles(DownloadId, Vec<u32>),
    PauseAll,
    ResumeAll,
    ClearFinished,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    Call(Command),
    Add(Box<AddRequest>),
    Inspect(u64, Source),
    Details(DownloadId),
    Stats,
    Reconnect,
    Copy(String),
    Open(PathBuf),
    Suspend,
    Redraw,
    Quit,
}

/// Errors are fit for the user.
#[derive(Debug)]
pub enum Answer {
    Done(Option<String>),
    Added(Result<Box<DownloadInfo>, String>),
    Inspected(u64, Result<TorrentPreview, String>),
    Details(DownloadId, Result<Box<DownloadDetails>, String>),
    Stats(Result<Stats, String>),
}

/// Something to say in the last line for a while.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    pub is_error: bool,
    until: Instant,
}

#[derive(Debug)]
pub struct Confirm {
    pub title: &'static str,
    pub text: String,
    pub choices: Vec<ConfirmChoice>,
    pub selected: usize,
}

#[derive(Debug)]
pub struct ConfirmChoice {
    pub key: char,
    pub label: &'static str,
    command: Option<Command>,
}

#[derive(Debug)]
pub enum Dialog {
    Add(Box<AddForm>),
    Confirm(Confirm),
    Limit { id: DownloadId, input: Input, error: Option<&'static str> },
    Help { offset: usize },
}

/// Links that are being added one after the other.
#[derive(Debug, Default)]
struct Adding {
    waiting: VecDeque<AddRequest>,
    current: String,
    total: usize,
    failures: Vec<(String, String)>,
    added: Vec<(DownloadId, String)>,
}

/// How soon a change should be on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dirty {
    No,
    Soon,
    Now,
}

pub struct App {
    pub look: Look,
    pub connection: Connection,
    /// The newest first.
    pub downloads: Vec<DownloadInfo>,
    pub settings: Option<Settings>,
    pub view: View,
    pub filter: Filter,
    pub search: Input,
    pub is_searching: bool,
    pub selected: Option<DownloadId>,
    /// Where the selected one was, for when it disappears.
    position: usize,
    pub offset: usize,
    /// Whether keys go to the details. Without a split they fill the screen then.
    pub in_details: bool,
    pub tab: Tab,
    pub details: Option<Box<DownloadDetails>>,
    pub details_offset: usize,
    pub files: FileList,
    pub stats: Option<Stats>,
    pub stats_offset: usize,
    pub dialog: Option<Dialog>,
    pub notice: Option<Notice>,
    pub orders: Vec<Order>,
    pub dirty: Dirty,

    // Set while drawing.
    pub split: Split,
    pub zones: Vec<(Rect, Click)>,
    /// Lines of the list, and of the page that scrolls.
    pub list_height: usize,
    pub page_height: usize,

    adding: Option<Adding>,
    waiting_links: Vec<String>,
    to_reveal: Option<DownloadId>,
    inspections: u64,
    details_asked: bool,
    details_due: Option<Instant>,
    stats_asked: bool,
    stats_due: Option<Instant>,
    last_click: Option<(Position, Instant)>,
}

impl App {
    pub fn new(look: Look, links: Vec<String>) -> Self {
        Self {
            look,
            connection: Connection::Starting,
            downloads: Vec::new(),
            settings: None,
            view: View::Downloads,
            filter: Filter::All,
            search: Input::default(),
            is_searching: false,
            selected: None,
            position: 0,
            offset: 0,
            in_details: false,
            tab: Tab::Overview,
            details: None,
            details_offset: 0,
            files: FileList::default(),
            stats: None,
            stats_offset: 0,
            dialog: None,
            notice: None,
            orders: Vec::new(),
            dirty: Dirty::Now,
            split: Split::None,
            zones: Vec::new(),
            list_height: 1,
            page_height: 1,
            adding: None,
            waiting_links: links,
            to_reveal: None,
            inspections: 0,
            details_asked: false,
            details_due: None,
            stats_asked: false,
            stats_due: None,
            last_click: None,
        }
    }

    pub fn needs_drawing(&mut self, dirty: Dirty) {
        self.dirty = self.dirty.max(dirty);
    }

    // What is there

    pub fn visible(&self) -> Vec<&DownloadInfo> {
        let search = self.search.text.trim().to_lowercase();
        let matches = |info: &&DownloadInfo| {
            self.filter.accepts(info.state)
                && (search.is_empty() || info.filename.to_lowercase().contains(&search))
        };
        self.downloads.iter().filter(matches).collect()
    }

    pub fn count(&self, filter: Filter) -> usize {
        self.downloads.iter().filter(|info| filter.accepts(info.state)).count()
    }

    pub fn current(&self) -> Option<&DownloadInfo> {
        let id = self.selected?;
        self.downloads.iter().find(|info| info.id == id)
    }

    /// Of the selected download, once the engine has sent them.
    pub fn current_details(&self) -> Option<&DownloadDetails> {
        self.details.as_deref().filter(|details| Some(details.id) == self.selected)
    }

    pub fn is_running(&self) -> bool {
        self.downloads.iter().any(|info| info.state.is_active() || info.state == DownloadState::Seeding)
    }

    pub fn shows_details(&self) -> bool {
        self.view == View::Downloads && (self.in_details || self.split != Split::None)
    }

    pub fn tabs(&self) -> Vec<Tab> {
        match self.current() {
            Some(info) if info.kind == Kind::Torrent => vec![Tab::Overview, Tab::Files, Tab::Peers],
            _ => vec![Tab::Overview],
        }
    }

    // From the engine

    pub fn snapshot(&mut self, snapshot: Snapshot) {
        self.downloads = snapshot.downloads;
        self.downloads.sort_by_key(|info| std::cmp::Reverse(info.id));
        self.connection = Connection::Connected;
        self.settings = Some(snapshot.settings);
        self.details_due = None;
        self.stats_due = None;
        self.settle();
        if !self.waiting_links.is_empty() {
            let links = std::mem::take(&mut self.waiting_links);
            self.open_form(&links);
        }
        self.needs_drawing(Dirty::Now);
    }

    pub fn event(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::Added(info) | EngineEvent::Updated(info) => self.upsert(info),
            EngineEvent::Removed(id) => {
                self.downloads.retain(|info| info.id != id);
                self.settle();
                self.needs_drawing(Dirty::Now);
            }
            EngineEvent::Settings(settings) => self.settings = Some(settings),
            EngineEvent::Status(_) => {}
        }
    }

    fn upsert(&mut self, info: DownloadInfo) {
        let id = info.id;
        let place = self.downloads.binary_search_by(|other| id.cmp(&other.id));
        let dirty = match place {
            Ok(index) => {
                let known = std::mem::replace(&mut self.downloads[index], info);
                let info = &self.downloads[index];
                let same = known.state == info.state && known.filename == info.filename;
                if !same && self.selected == Some(id) {
                    self.details_due = None;
                }
                if same { Dirty::Soon } else { Dirty::Now }
            }
            Err(index) => {
                self.downloads.insert(index, info);
                Dirty::Now
            }
        };
        if dirty == Dirty::Now {
            self.settle();
        }
        self.needs_drawing(dirty);
    }

    pub fn lost(&mut self, error: String) {
        self.connection = Connection::Lost(error);
        self.needs_drawing(Dirty::Now);
    }

    pub fn stopped(&mut self) {
        self.connection = Connection::Stopped;
        self.needs_drawing(Dirty::Now);
    }

    pub fn answer(&mut self, answer: Answer, now: Instant) {
        match answer {
            Answer::Done(None) => self.details_due = None,
            Answer::Done(Some(error)) => {
                self.details_due = None;
                self.say(error, true, now);
            }
            Answer::Added(result) => self.added(result, now),
            Answer::Inspected(number, result) => {
                if let Some(Dialog::Add(form)) = &mut self.dialog {
                    form.inspected(number, result);
                    self.needs_drawing(Dirty::Now);
                }
            }
            Answer::Details(id, result) => {
                self.details_asked = false;
                if let Ok(details) = result
                    && self.selected == Some(id)
                {
                    let is_first = self.current_details().is_none();
                    self.details = Some(details);
                    self.needs_drawing(if is_first { Dirty::Now } else { Dirty::Soon });
                }
            }
            Answer::Stats(result) => {
                self.stats_asked = false;
                if let Ok(stats) = result {
                    self.stats = Some(stats);
                    self.needs_drawing(Dirty::Soon);
                }
            }
        }
    }

    /// Asks for what is visible and forgets what is over. Returns when to come back.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        if self.notice.as_ref().is_some_and(|notice| now >= notice.until) {
            self.notice = None;
            self.needs_drawing(Dirty::Now);
        }
        let mut next = self.notice.as_ref().map(|notice| notice.until);
        let mut wake = |time: Instant| next = Some(next.map_or(time, |next: Instant| next.min(time)));
        if self.connection != Connection::Connected {
            return next;
        }

        let is_moving = |info: &DownloadInfo| info.state.is_active() || info.state == DownloadState::Seeding;
        if let Some(info) = self.current().filter(|_| self.shows_details()) {
            let (id, is_moving) = (info.id, is_moving(info));
            let wants_more = is_moving || self.current_details().is_none();
            if !self.details_asked && self.details_due.is_none_or(|due| wants_more && now >= due) {
                self.details_asked = true;
                self.details_due = Some(now + VIEW_INTERVAL);
                self.orders.push(Order::Details(id));
            }
            if let Some(due) = self.details_due.filter(|_| wants_more && !self.details_asked) {
                wake(due);
            }
        }

        if self.view == View::Statistics || self.is_running() {
            if !self.stats_asked && self.stats_due.is_none_or(|due| now >= due) {
                self.stats_asked = true;
                self.stats_due = Some(now + VIEW_INTERVAL);
                self.orders.push(Order::Stats);
            }
            if let Some(due) = self.stats_due.filter(|_| !self.stats_asked) {
                wake(due);
            }
        }
        next
    }

    // Selection

    /// Keeps the selection on something visible.
    fn settle(&mut self) {
        if let Some(id) = self.to_reveal
            && self.downloads.iter().any(|info| info.id == id)
        {
            self.to_reveal = None;
            self.reveal(id);
        }
        let ids: Vec<DownloadId> = self.visible().iter().map(|info| info.id).collect();
        match self.selected.and_then(|id| ids.iter().position(|other| *other == id)) {
            Some(position) => self.position = position,
            None => {
                self.position = self.position.min(ids.len().saturating_sub(1));
                self.choose(ids.get(self.position).copied());
            }
        }
    }

    fn choose(&mut self, id: Option<DownloadId>) {
        if self.selected == id {
            return;
        }
        self.selected = id;
        self.details = None;
        self.details_due = None;
        self.details_offset = 0;
        self.files = FileList::default();
        if !self.tabs().contains(&self.tab) {
            self.tab = Tab::Overview;
        }
        if id.is_none() {
            self.in_details = false;
        }
    }

    pub fn select(&mut self, id: DownloadId) {
        self.choose(Some(id));
        self.settle();
    }

    fn reveal(&mut self, id: DownloadId) {
        self.search = Input::default();
        self.is_searching = false;
        if self.filter == Filter::Finished {
            self.filter = Filter::All;
        }
        self.view = View::Downloads;
        self.choose(Some(id));
    }

    fn move_to(&mut self, position: usize) {
        let ids: Vec<DownloadId> = self.visible().iter().map(|info| info.id).collect();
        if let Some(id) = ids.get(position.min(ids.len().saturating_sub(1))) {
            self.select(*id);
        }
    }

    fn move_by(&mut self, delta: isize) {
        self.move_to(self.position.saturating_add_signed(delta));
    }

    // Messages

    pub fn say(&mut self, text: impl Into<String>, is_error: bool, now: Instant) {
        self.notice = Some(Notice { text: text.into(), is_error, until: now + NOTICE_TIME });
        self.needs_drawing(Dirty::Now);
    }

    // From the terminal

    pub fn terminal(&mut self, events: Vec<Event>, now: Instant) {
        let events = match pasted(&events) {
            Some((text, enter)) => {
                let enter = enter.filter(|_| matches!(self.dialog, Some(Dialog::Add(_))));
                [Some(Event::Paste(text)), enter].into_iter().flatten().collect()
            }
            None => events,
        };
        for event in events {
            match event {
                Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key, now),
                Event::Paste(text) => self.paste(&text, now),
                Event::Mouse(mouse) => {
                    let position = Position::new(mouse.column, mouse.row);
                    match mouse.kind {
                        MouseEventKind::Down(MouseButton::Left) => self.click(position, now),
                        MouseEventKind::ScrollUp => self.wheel(position, false, now),
                        MouseEventKind::ScrollDown => self.wheel(position, true, now),
                        _ => continue,
                    }
                }
                Event::Resize(..) => {}
                _ => continue,
            }
            self.needs_drawing(Dirty::Now);
        }
    }

    fn paste(&mut self, text: &str, now: Instant) {
        match &mut self.dialog {
            Some(Dialog::Add(form)) => form.paste(text),
            Some(Dialog::Limit { input, .. }) => input.insert(text.trim()),
            Some(_) => {}
            None => match find_links(text) {
                links if links.is_empty() && self.is_searching => {
                    self.search.insert(text.trim());
                    self.settle();
                }
                links if links.is_empty() => self.say("There is no link in what you pasted", false, now),
                links => self.open_form(&links),
            },
        }
    }

    fn click(&mut self, position: Position, now: Instant) {
        let is_double = self
            .last_click
            .is_some_and(|(last, time)| last == position && now - time < Duration::from_millis(500));
        self.last_click = (!is_double).then_some((position, now));
        let hit = self.zones.iter().rev().find(|(area, _)| area.contains(position)).map(|(_, click)| *click);
        self.notice = None;
        match hit {
            None | Some(Click::Nothing) => {}
            Some(Click::Press(code)) => self.key(KeyEvent::new(code, KeyModifiers::NONE), now),
            Some(Click::View(view)) => self.view = view,
            Some(Click::Filter(filter)) => self.set_filter(filter),
            Some(Click::Row(id)) => {
                self.in_details = is_double;
                self.select(id);
            }
            Some(Click::Details) => self.in_details = true,
            Some(Click::Tab(tab)) => self.open_tab(tab),
            Some(Click::File(index)) => match &mut self.dialog {
                Some(Dialog::Add(form)) => form.click_file(index),
                _ => {
                    self.in_details = true;
                    self.files.cursor = index;
                    self.toggle_file(now);
                }
            },
            Some(Click::Field(field)) => {
                if let Some(Dialog::Add(form)) = &mut self.dialog {
                    let outcome = form.click(field);
                    self.form_done(outcome);
                }
            }
            Some(Click::Choice(index)) => self.confirm(index),
        }
    }

    fn wheel(&mut self, position: Position, down: bool, now: Instant) {
        let over_details = self
            .zones
            .iter()
            .any(|(area, click)| area.contains(position) && matches!(click, Click::Details | Click::File(_)));
        let code = if down { KeyCode::Down } else { KeyCode::Up };
        let in_details = self.in_details;
        self.in_details = over_details || self.in_details_page();
        for _ in 0..3 {
            self.key(KeyEvent::new(code, KeyModifiers::NONE), now);
        }
        self.in_details = in_details;
    }

    /// The details fill the screen.
    pub fn in_details_page(&self) -> bool {
        self.in_details && self.split == Split::None
    }

    pub fn key(&mut self, key: KeyEvent, now: Instant) {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if control => return self.orders.push(Order::Quit),
            KeyCode::Char('z') if control => return self.orders.push(Order::Suspend),
            KeyCode::Char('l') if control => return self.orders.push(Order::Redraw),
            _ => {}
        }
        self.notice = None;
        match &mut self.dialog {
            Some(Dialog::Add(form)) => {
                let outcome = form.key(key);
                self.form_done(outcome);
            }
            Some(Dialog::Confirm(_)) => self.key_in_confirm(key),
            Some(Dialog::Limit { .. }) => self.key_in_limit(key),
            Some(Dialog::Help { offset }) => match scroll(key, *offset, self.page_height) {
                Some(moved) => *offset = moved,
                None => self.dialog = None,
            },
            None if self.is_searching => self.key_in_search(key),
            None => self.key_in_view(key, now),
        }
    }

    fn key_in_search(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.is_searching = false;
                self.search = Input::default();
                self.settle();
            }
            KeyCode::Enter | KeyCode::Tab => self.is_searching = false,
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            _ => {
                if self.search.key(key) {
                    self.position = 0;
                    self.settle();
                }
            }
        }
    }

    fn key_in_view(&mut self, key: KeyEvent, now: Instant) {
        if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT {
            match key.code {
                KeyCode::Char('q') => return self.orders.push(Order::Quit),
                KeyCode::Char('?') | KeyCode::F(1) => return self.dialog = Some(Dialog::Help { offset: 0 }),
                KeyCode::Char('a') => return self.open_form(&[]),
                KeyCode::Char('1') => return self.view = View::Downloads,
                KeyCode::Char('2') => return self.view = View::Statistics,
                KeyCode::Char('r') if self.connection != Connection::Connected => {
                    self.connection = Connection::Starting;
                    return self.orders.push(Order::Reconnect);
                }
                #[cfg(debug_assertions)]
                KeyCode::F(12) if std::env::var_os("LDM_TEST_PANIC").is_some() => panic!("asked to panic"),
                _ => {}
            }
        }
        match self.view {
            View::Statistics => self.key_in_statistics(key),
            View::Downloads if self.in_details && self.current().is_some() => self.key_in_details(key, now),
            View::Downloads => self.key_in_list(key, now),
        }
    }

    fn key_in_statistics(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab | KeyCode::Char('s') => {
                self.view = View::Downloads
            }
            _ => {
                if let Some(offset) = scroll(key, self.stats_offset, self.page_height) {
                    self.stats_offset = offset;
                }
            }
        }
    }

    fn key_in_list(&mut self, key: KeyEvent, now: Instant) {
        let page = self.list_height.max(2) as isize - 1;
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::PageUp => self.move_by(-page),
            KeyCode::PageDown => self.move_by(page),
            KeyCode::Char('u') if control => self.move_by(-page / 2),
            KeyCode::Char('d') if control => self.move_by(page / 2),
            KeyCode::Char('b') if control => self.move_by(-page),
            KeyCode::Char('f') if control => self.move_by(page),
            KeyCode::Home | KeyCode::Char('g') => self.move_to(0),
            KeyCode::End | KeyCode::Char('G') => self.move_to(usize::MAX),
            KeyCode::Enter | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                self.in_details = self.current().is_some();
            }
            KeyCode::Esc => {
                if !self.search.text.is_empty() {
                    self.search = Input::default();
                } else if self.filter != Filter::All {
                    self.filter = Filter::All;
                }
                self.settle();
            }
            _ => self.key_on_download(key, now),
        }
    }

    fn key_in_details(&mut self, key: KeyEvent, now: Instant) {
        let tabs = self.tabs();
        let at = tabs.iter().position(|tab| *tab == self.tab).unwrap_or(0);
        match key.code {
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Tab | KeyCode::BackTab => self.in_details = false,
            KeyCode::Left if at == 0 => self.in_details = false,
            KeyCode::Left => self.open_tab(tabs[at - 1]),
            KeyCode::Right => self.open_tab(tabs[(at + 1).min(tabs.len() - 1)]),
            _ if self.tab == Tab::Files => {
                let count = self.torrent_files().map_or(0, |files| tree(files).len());
                if self.files.key(key, count) {
                    return;
                }
                match key.code {
                    KeyCode::Char(' ') if count > 0 => self.toggle_file(now),
                    KeyCode::Char('*') if count > 0 => self.change_files(files::toggle_all, now),
                    _ => self.key_on_download(key, now),
                }
            }
            _ => match scroll(key, self.details_offset, self.page_height) {
                Some(offset) => self.details_offset = offset,
                None => self.key_on_download(key, now),
            },
        }
    }

    /// Keys that mean the same in the list and in the details.
    fn key_on_download(&mut self, key: KeyEvent, now: Instant) {
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        match key.code {
            KeyCode::Char('/') => {
                self.in_details = false;
                self.is_searching = !self.downloads.is_empty();
            }
            KeyCode::Char('f') => {
                let next = match self.filter {
                    Filter::All => Filter::Active,
                    Filter::Active => Filter::Finished,
                    Filter::Finished => Filter::All,
                };
                self.set_filter(next);
            }
            KeyCode::Char('s') => self.view = View::Statistics,
            KeyCode::Char('P') => self.call(Command::PauseAll),
            KeyCode::Char('R') => self.call(Command::ResumeAll),
            KeyCode::Char('c') => self.clear_finished(now),
            code => {
                if let Some(info) = self.current().cloned() {
                    self.key_on(&info, code, now);
                }
            }
        }
    }

    fn key_on(&mut self, info: &DownloadInfo, code: KeyCode, now: Instant) {
        let id = info.id;
        match code {
            KeyCode::Char(' ') if info.state.can_pause() => self.call(Command::Pause(id)),
            KeyCode::Char(' ') if info.state.can_resume() => self.call(Command::Resume(id)),
            KeyCode::Char(' ') => self.say("This download is complete. o opens the file", false, now),
            KeyCode::Char('d') | KeyCode::Delete => self.ask_to_remove(info),
            KeyCode::Char('x') if info.state.can_cancel() => self.ask_to_cancel(info),
            KeyCode::Char('+' | '=') => self.change_priority(info, true, now),
            KeyCode::Char('-') => self.change_priority(info, false, now),
            KeyCode::Char('l') if is_unfinished(info) => {
                let text = if info.speed_limit > 0 { format::speed(info.speed_limit) } else { String::new() };
                self.dialog = Some(Dialog::Limit { id, input: Input::new(&text), error: None });
            }
            KeyCode::Char('o') if info.state.has_file() => self.orders.push(Order::Open(info.path())),
            KeyCode::Char('o') => self.say("The file is not complete yet", false, now),
            KeyCode::Char('O') => self.orders.push(Order::Open(info.directory.clone())),
            KeyCode::Char('y') if !info.url.is_empty() => {
                self.orders.push(Order::Copy(info.url.clone()));
                self.say("Link sent to the clipboard, if this terminal allows it", false, now);
            }
            _ => {}
        }
    }

    fn call(&mut self, command: Command) {
        self.orders.push(Order::Call(command));
    }

    fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.position = 0;
        self.settle();
    }

    fn open_tab(&mut self, tab: Tab) {
        self.in_details = true;
        self.tab = tab;
        self.details_offset = 0;
    }

    fn change_priority(&mut self, info: &DownloadInfo, up: bool, now: Instant) {
        if !is_unfinished(info) {
            return self.say("Only downloads that still wait or run have a priority", false, now);
        }
        let priority = match (info.priority, up) {
            (Priority::Low, true) | (Priority::High, false) => Priority::Normal,
            (_, true) => Priority::High,
            (_, false) => Priority::Low,
        };
        if priority != info.priority {
            self.call(Command::SetPriority(info.id, priority));
        }
        self.say(format!("Priority: {}", priority_name(priority)), false, now);
    }

    // Files of a torrent

    fn torrent_files(&self) -> Option<&Vec<ldm_ipc::types::TorrentFile>> {
        self.current_details()?.torrent.as_ref().map(|torrent| &torrent.files)
    }

    fn toggle_file(&mut self, now: Instant) {
        let list = self.files.clone();
        self.change_files(|files| list.toggle(files), now);
    }

    fn change_files(&mut self, change: impl FnOnce(&mut [ldm_ipc::types::TorrentFile]), now: Instant) {
        let Some(id) = self.selected else { return };
        let details = self.details.as_mut().filter(|details| details.id == id);
        let Some(torrent) = details.and_then(|details| details.torrent.as_mut()) else { return };
        let mut changed = torrent.files.clone();
        change(&mut changed);
        let chosen = files::chosen(&changed);
        if chosen.is_empty() {
            return self.say("At least one file has to stay chosen", false, now);
        }
        torrent.files = changed;
        self.call(Command::SelectFiles(id, chosen));
    }

    // Dialogs

    fn ask(&mut self, title: &'static str, text: String, choices: Vec<ConfirmChoice>, selected: usize) {
        self.dialog = Some(Dialog::Confirm(Confirm { title, text, choices, selected }));
    }

    fn ask_to_remove(&mut self, info: &DownloadInfo) {
        let id = info.id;
        let name = clean(&info.filename);
        let remove = |key, label, delete_file| ConfirmChoice {
            key,
            label,
            command: Some(Command::Remove { id, delete_file }),
        };
        let keep = ConfirmChoice { key: 'n', label: "Keep", command: None };
        if info.state.has_file() {
            let text = match info.state {
                DownloadState::Seeding => format!("“{name}” is then no longer sent to others."),
                _ => format!("“{name}” disappears from the list."),
            };
            let choices =
                vec![remove('y', "Remove", false), remove('f', "Remove and delete file", true), keep];
            self.ask("Remove download?", text, choices, 0);
        } else if info.state == DownloadState::Cancelled || info.downloaded == 0 {
            let text = format!("“{name}” disappears from the list.");
            self.ask("Remove download?", text, vec![remove('y', "Remove", false), keep], 0);
        } else {
            let text = format!("“{name}” is not finished. The part downloaded so far will be deleted.");
            self.ask("Remove download?", text, vec![remove('y', "Remove", false), keep], 1);
        }
    }

    fn ask_to_cancel(&mut self, info: &DownloadInfo) {
        if info.downloaded == 0 {
            return self.call(Command::Cancel(info.id));
        }
        let text = format!("The part of “{}” downloaded so far will be deleted.", clean(&info.filename));
        let choices = vec![
            ConfirmChoice { key: 'y', label: "Cancel download", command: Some(Command::Cancel(info.id)) },
            ConfirmChoice { key: 'n', label: "Keep", command: None },
        ];
        self.ask("Cancel download?", text, choices, 1);
    }

    fn clear_finished(&mut self, now: Instant) {
        // Retrying a failed one continues where it stopped.
        let has_part = |info: &DownloadInfo| info.state == DownloadState::Failed && info.downloaded > 0;
        if self.count(Filter::Finished) == 0 {
            self.say("There is nothing finished to clear", false, now);
        } else if self.downloads.iter().any(has_part) {
            let text = "Some failed downloads could still be continued. The parts downloaded so far will be deleted.";
            let choices = vec![
                ConfirmChoice { key: 'y', label: "Clear", command: Some(Command::ClearFinished) },
                ConfirmChoice { key: 'n', label: "Keep", command: None },
            ];
            self.ask("Clear failed downloads too?", text.into(), choices, 1);
        } else {
            self.call(Command::ClearFinished);
            self.say("Cleared the finished downloads. The files stay", false, now);
        }
    }

    fn key_in_confirm(&mut self, key: KeyEvent) {
        let Some(Dialog::Confirm(confirm)) = &mut self.dialog else { return };
        let count = confirm.choices.len();
        match key.code {
            KeyCode::Left | KeyCode::Up | KeyCode::BackTab => {
                confirm.selected = (confirm.selected + count - 1) % count;
            }
            KeyCode::Right | KeyCode::Down | KeyCode::Tab => {
                confirm.selected = (confirm.selected + 1) % count
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let selected = confirm.selected;
                self.confirm(selected);
            }
            KeyCode::Esc | KeyCode::Char('q') => self.dialog = None,
            KeyCode::Char(c) => {
                if let Some(index) = confirm.choices.iter().position(|choice| choice.key == c) {
                    self.confirm(index);
                }
            }
            _ => {}
        }
    }

    fn confirm(&mut self, index: usize) {
        if let Some(Dialog::Confirm(mut confirm)) = self.dialog.take()
            && let Some(command) = confirm.choices.swap_remove(index).command
        {
            self.call(command);
        }
    }

    fn key_in_limit(&mut self, key: KeyEvent) {
        let Some(Dialog::Limit { id, input, error }) = &mut self.dialog else { return };
        *error = None;
        match key.code {
            KeyCode::Esc => self.dialog = None,
            KeyCode::Enter => {
                let text = input.text.trim();
                match if text.is_empty() { Some(0) } else { format::parse_speed(text) } {
                    Some(limit) => {
                        let command = Command::SetLimit(*id, limit);
                        self.dialog = None;
                        self.call(command);
                    }
                    None => *error = Some("Type a speed such as 500k or 1.5M."),
                }
            }
            _ => drop(input.key(key)),
        }
    }

    // Adding

    fn open_form(&mut self, links: &[String]) {
        if let Some(Dialog::Add(form)) = &mut self.dialog {
            return form.add_links(links);
        }
        match &self.settings {
            Some(settings) if self.connection == Connection::Connected => {
                self.dialog = Some(Dialog::Add(Box::new(AddForm::new(settings, links))));
            }
            _ => self.waiting_links.extend_from_slice(links),
        }
    }

    fn form_done(&mut self, outcome: Outcome) {
        let Some(Dialog::Add(form)) = &mut self.dialog else { return };
        match outcome {
            Outcome::Stay => {}
            Outcome::Close => {
                if let Some(adding) = &mut self.adding {
                    adding.waiting.clear();
                }
                self.dialog = None;
            }
            Outcome::Inspect(source) => {
                self.inspections += 1;
                if let Stage::Files(choice) = &mut form.stage {
                    choice.number = self.inspections;
                }
                self.orders.push(Order::Inspect(self.inspections, source));
            }
            Outcome::Add(requests) => {
                form.is_busy = true;
                self.adding =
                    Some(Adding { total: requests.len(), waiting: requests.into(), ..Adding::default() });
                self.add_next();
            }
        }
    }

    /// Returns whether there was another one.
    fn add_next(&mut self) -> bool {
        let Some(adding) = &mut self.adding else { return false };
        let Some(request) = adding.waiting.pop_front() else { return false };
        adding.current = if request.url.is_empty() { "The torrent file".into() } else { request.url.clone() };
        self.orders.push(Order::Add(Box::new(request)));
        true
    }

    fn added(&mut self, result: Result<Box<DownloadInfo>, String>, now: Instant) {
        let Some(adding) = &mut self.adding else { return };
        match result {
            Ok(info) => adding.added.push((info.id, info.filename)),
            Err(message) => adding.failures.push((std::mem::take(&mut adding.current), message)),
        }
        if self.add_next() {
            return;
        }
        let Some(adding) = self.adding.take() else { return };
        self.needs_drawing(Dirty::Now);
        match adding.added.as_slice() {
            [] => {}
            [(_, name)] => self.say(format!("Added {}", clean(name)), false, now),
            added => self.say(format!("Added {} downloads", added.len()), false, now),
        }
        // Its event comes over another connection, so it may not be in the list yet.
        self.to_reveal = adding.added.last().map(|(id, _)| *id);
        self.settle();

        if adding.failures.is_empty() {
            if matches!(self.dialog, Some(Dialog::Add(_))) {
                self.dialog = None;
            }
            return;
        }
        let text = describe_failures(adding.total, &adding.failures);
        let Some(Dialog::Add(form)) = &mut self.dialog else {
            return self.say(adding.failures[0].1.clone(), true, now);
        };
        form.is_busy = false;
        form.stage = Stage::Form;
        form.focus = Field::Links;
        if adding.failures.len() < adding.total {
            let left: Vec<&str> = adding.failures.iter().map(|(link, _)| link.as_str()).collect();
            form.links = Input::multiline(&left.join("\n"));
        }
        form.error = Some(text);
    }
}

/// Speed and priority still matter.
pub fn is_unfinished(info: &DownloadInfo) -> bool {
    !info.state.is_finished() && !info.state.has_file()
}

/// Moves through a page of text. `None` if the key does something else.
fn scroll(key: KeyEvent, offset: usize, height: usize) -> Option<usize> {
    let page = height.max(2) - 1;
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    // Drawing limits it to what is there.
    Some(match key.code {
        KeyCode::Up | KeyCode::Char('k') => offset.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') => offset.saturating_add(1),
        KeyCode::PageUp => offset.saturating_sub(page),
        KeyCode::PageDown => offset.saturating_add(page),
        KeyCode::Char('u') if control => offset.saturating_sub(page / 2),
        KeyCode::Char('d') if control => offset.saturating_add(page / 2),
        KeyCode::Home | KeyCode::Char('g') => 0,
        KeyCode::End | KeyCode::Char('G') => usize::MAX,
        _ => return None,
    })
}

/// Recognises links that arrive as keys, because the terminal does not mark what is pasted. Also
/// returns an Enter at the end.
fn pasted(events: &[Event]) -> Option<(String, Option<Event>)> {
    if events.len() < PASTED {
        return None;
    }
    let mut text = String::new();
    for event in events {
        let Event::Key(key) = event else { return None };
        match key.code {
            _ if key.kind == KeyEventKind::Release => {}
            _ if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => return None,
            KeyCode::Char(c) => text.push(c),
            KeyCode::Enter => text.push('\n'),
            _ => return None,
        }
    }
    if find_links(&text).is_empty() {
        return None;
    }
    let is_single = text.trim_end().lines().count() == 1;
    let enter = text.ends_with('\n') && is_single;
    Some((text, enter.then(|| Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)))))
}
