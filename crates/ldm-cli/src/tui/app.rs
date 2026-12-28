//! What is shown and how it changes. Knows neither the terminal nor the engine: orders for them
//! collect in `orders`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ldm_ipc::protocol::error_code;
use ldm_ipc::types::{
    AddRequest, Category, DownloadDetails, DownloadId, DownloadInfo, DownloadState, EngineEvent,
    EngineStatus, IfKnown, Kind, Link, MediaPreview, MediaTools, PageLinks, Priority, QueueMove, Settings,
    SettingsPatch, Snapshot, Stats, TorrentPreview, WhenDone, format,
};
use ratatui_core::layout::{Position, Rect};

use super::ask::{About, Ask, Reply};
use super::engine::Refusal;
use super::files::{self, FileList};
use super::form::{AddForm, Field, Outcome, Stage, Want, describe_failures, find_links};
use super::input::Input;
use super::menu::{self, Act, Menu};
use super::options::{Change, Options, turned};
use super::page::{self, Page};
use crate::add::is_planned;
use crate::advice::{self, Advice, can_unpack};
use crate::look::Look;
use crate::output::{clean, priority_name};
use crate::platform::is_web_page;
use crate::secret::mask;
use crate::torrent::{Source, tree};

const VIEW_INTERVAL: Duration = Duration::from_secs(1);
const COUNTDOWN: Duration = Duration::from_secs(1);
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
    Settings,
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
    /// A category, by its place in the settings.
    Category(usize),
    Row(DownloadId),
    Details,
    Tab(Tab),
    File(usize),
    Field(Field),
    Choice(usize),
    /// A line of the settings.
    Option(usize),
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
    Queue(DownloadId, QueueMove),
    StartAt(DownloadId, Option<u64>),
    Unpack(DownloadId),
    AwaitLink(DownloadId, bool),
    Renew(DownloadId, String),
    Relocate { id: DownloadId, filename: Option<String>, directory: Option<PathBuf> },
    Update(Box<SettingsPatch>),
    WhenDone(WhenDone),
    PauseAll,
    ResumeAll,
    ClearFinished,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    Call(Command),
    Add(Box<AddRequest>),
    Inspect(u64, Source),
    /// What stands in each of these lines.
    ReadLinks(Vec<String>),
    LookAtVideo(String),
    LookAtPage(String),
    Tools(ToolsAsk),
    Details(DownloadId),
    Stats,
    Reconnect,
    Copy(String),
    /// The first of them that is there.
    Open(Vec<PathBuf>),
    /// A web page, in the browser.
    Browse(String),
    Suspend,
    Redraw,
    Quit,
}

/// About the programs for videos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolsAsk {
    Show,
    Get,
    Remove,
}

/// Errors are fit for the user.
#[derive(Debug)]
pub enum Answer {
    Done(Option<String>),
    /// It worked, and there is something to say about it.
    Told(String),
    Added(Result<Box<DownloadInfo>, Refusal>),
    Inspected(u64, Result<TorrentPreview, String>),
    LinksRead(Vec<String>, Vec<Vec<Link>>),
    Video(String, Result<Box<MediaPreview>, Refusal>),
    Page(String, Result<PageLinks, String>),
    Tools(Result<MediaTools, String>),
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
    /// Comes back afterwards.
    behind: Option<Box<AddForm>>,
}

#[derive(Debug)]
pub struct ConfirmChoice {
    pub key: char,
    pub label: &'static str,
    act: ConfirmAct,
}

#[derive(Debug)]
enum ConfirmAct {
    Nothing,
    Call(Command),
    /// What is in the list already.
    AddAgain(Vec<AddRequest>),
    RemoveTools,
}

#[derive(Debug)]
pub enum Dialog {
    Add(Box<AddForm>),
    Confirm(Confirm),
    Ask(Ask),
    Menu(Menu),
    Page(Box<Page>),
    /// Those for videos.
    Programs,
    Help {
        offset: usize,
    },
}

/// Links that are being added one after the other.
#[derive(Debug, Default)]
struct Adding {
    waiting: VecDeque<AddRequest>,
    current: Option<AddRequest>,
    total: usize,
    failures: Vec<(String, String)>,
    /// In the list already.
    known: Vec<AddRequest>,
    added: Vec<DownloadInfo>,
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
    pub status: EngineStatus,
    pub view: View,
    pub filter: Filter,
    /// Of [`Category::id`].
    pub category: Option<String>,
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
    pub options: Options,
    pub tools: Option<MediaTools>,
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
    tools_asked: bool,
    tools_due: Option<Instant>,
    /// When the seconds of the last minute are to be counted again.
    countdown_due: Option<Instant>,
    last_click: Option<(Position, Instant)>,
}

impl App {
    pub fn new(look: Look, links: Vec<String>) -> Self {
        Self {
            look,
            connection: Connection::Starting,
            downloads: Vec::new(),
            settings: None,
            status: EngineStatus::default(),
            view: View::Downloads,
            filter: Filter::All,
            category: None,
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
            options: Options::default(),
            tools: None,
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
            tools_asked: false,
            tools_due: None,
            countdown_due: None,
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
                && (self.category.is_none() || info.category == self.category)
                && (search.is_empty() || info.filename.to_lowercase().contains(&search))
        };
        self.downloads.iter().filter(matches).collect()
    }

    pub fn count(&self, filter: Filter) -> usize {
        self.downloads.iter().filter(|info| filter.accepts(info.state)).count()
    }

    pub fn categories(&self) -> &[Category] {
        self.settings.as_ref().map_or(&[], |settings| &settings.categories)
    }

    /// The categories that have downloads, with their place in the settings and how many there are.
    pub fn used_categories(&self) -> Vec<(usize, &Category, usize)> {
        let count = |category: &Category| {
            let has_it = |info: &&DownloadInfo| info.category.as_ref() == Some(&category.id);
            self.downloads.iter().filter(has_it).count()
        };
        let counted = self.categories().iter().enumerate().map(|(index, it)| (index, it, count(it)));
        counted.filter(|(_, _, count)| *count > 0).collect()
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
        self.status = snapshot.status;
        self.details_due = None;
        self.stats_due = None;
        // Their answers may have been lost with the engine.
        (self.tools_asked, self.tools_due) = (false, None);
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
            EngineEvent::Settings(settings) => {
                self.settings = Some(settings);
                self.settle();
                self.needs_drawing(Dirty::Now);
            }
            EngineEvent::Status(status) => {
                self.status = status;
                self.countdown_due = None;
                self.needs_drawing(Dirty::Now);
            }
        }
    }

    fn upsert(&mut self, info: DownloadInfo) {
        let id = info.id;
        let place = self.downloads.binary_search_by(|other| id.cmp(&other.id));
        let dirty = match place {
            Ok(index) => {
                let known = std::mem::replace(&mut self.downloads[index], info);
                let info = &self.downloads[index];
                let same = known.state == info.state
                    && known.filename == info.filename
                    && known.awaits_link == info.awaits_link
                    && known.unpacked == info.unpacked;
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
            Answer::Told(news) => {
                self.details_due = None;
                self.say(news, false, now);
            }
            Answer::Added(result) => self.added(result, now),
            Answer::LinksRead(lines, found) => {
                self.with_form(|form| form.links_read(&lines, found));
            }
            Answer::Video(url, result) => self.with_form(|form| form.looked_at(&url, result)),
            Answer::Page(url, result) => {
                if let (Some(Dialog::Page(page)), Some(settings)) = (&mut self.dialog, &self.settings) {
                    page.looked_at(&url, result, settings);
                    self.needs_drawing(Dirty::Now);
                }
            }
            Answer::Tools(result) => {
                self.tools_asked = false;
                match result {
                    Ok(tools) => {
                        self.with_form(|form| {
                            form.set_tools(&tools);
                            Outcome::Stay
                        });
                        self.tools = Some(tools);
                        self.needs_drawing(Dirty::Now);
                    }
                    Err(error) => self.say(error, true, now),
                }
            }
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

        let gets_tools = self.tools.as_ref().is_some_and(|tools| tools.progress.is_some());
        let wants_tools = self.tools.is_none() || gets_tools;
        if self.shows_tools() && wants_tools {
            if !self.tools_asked && self.tools_due.is_none_or(|due| now >= due) {
                self.ask_tools(ToolsAsk::Show, now);
            }
            if let Some(due) = self.tools_due.filter(|_| !self.tools_asked) {
                wake(due);
            }
        }

        if self.status.when_done_at.is_some() {
            let due = *self.countdown_due.get_or_insert(now + COUNTDOWN);
            if now >= due {
                self.countdown_due = Some(now + COUNTDOWN);
                self.needs_drawing(Dirty::Now);
            }
            wake(self.countdown_due.unwrap_or(due));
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

    fn shows_tools(&self) -> bool {
        match &self.dialog {
            Some(Dialog::Add(form)) => form.shows_tools(),
            Some(Dialog::Programs) => true,
            _ => self.view == View::Settings,
        }
    }

    fn ask_tools(&mut self, ask: ToolsAsk, now: Instant) {
        self.tools_asked = true;
        self.tools_due = Some(now + VIEW_INTERVAL);
        self.orders.push(Order::Tools(ask));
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
        self.category = None;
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
                let enter = enter.filter(|_| matches!(self.dialog, Some(Dialog::Add(_) | Dialog::Ask(_))));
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
            Some(Dialog::Add(form)) => {
                form.paste(text);
                self.carry_out_wants();
            }
            Some(Dialog::Ask(ask)) => ask.input.insert(text.trim()),
            Some(Dialog::Page(page)) => page.paste(text),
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
            Some(Click::Category(index)) => {
                let id = self.categories().get(index).map(|category| category.id.clone());
                self.set_category(id.filter(|id| self.category.as_ref() != Some(id)));
            }
            Some(Click::Option(row)) => {
                let change = self.options.click(row);
                self.change_option(change, now);
            }
            Some(Click::Row(id)) => {
                self.in_details = is_double;
                self.select(id);
            }
            Some(Click::Details) => self.in_details = true,
            Some(Click::Tab(tab)) => self.open_tab(tab),
            Some(Click::File(index)) => match &mut self.dialog {
                Some(Dialog::Add(form)) => form.click_file(index),
                Some(Dialog::Page(page)) => page.click(index),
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
            Some(Click::Choice(index)) => match &self.dialog {
                Some(Dialog::Menu(menu)) => {
                    let choice = menu.choose(index);
                    self.menu_done(choice, now);
                }
                _ => self.confirm(index, now),
            },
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
            Some(Dialog::Confirm(_)) => self.key_in_confirm(key, now),
            Some(Dialog::Ask(ask)) => match ask.key(key, self.settings.as_ref()) {
                Reply::Stay => {}
                Reply::Close => self.dialog = None,
                Reply::Call(command) => {
                    self.dialog = None;
                    if matches!(command, Command::Relocate { .. } | Command::Renew(..)) {
                        self.say("Asking the download engine…", false, now);
                    }
                    self.call(command);
                }
                Reply::Page(url) => {
                    self.orders.push(Order::LookAtPage(url.clone()));
                    self.dialog = Some(Dialog::Page(Box::new(Page::new(url))));
                }
            },
            Some(Dialog::Menu(menu)) => {
                let choice = menu.key(key);
                self.menu_done(choice, now);
            }
            Some(Dialog::Page(page)) => match page.key(key, self.settings.as_ref()) {
                page::Outcome::Stay => {}
                page::Outcome::Close => self.dialog = None,
                page::Outcome::Add(requests) => {
                    self.dialog = None;
                    self.start_adding(unless_known(requests), now);
                }
            },
            Some(Dialog::Programs) => self.key_in_programs(key, now),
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
                KeyCode::Char('3' | ',') => return self.view = View::Settings,
                KeyCode::Char('p') => return self.ask(About::Page, ""),
                KeyCode::Char('w') if self.status.when_done_at.is_some() => {
                    return self.call(Command::WhenDone(WhenDone::Nothing));
                }
                KeyCode::Char('w') => {
                    return self.dialog = Some(Dialog::Menu(Menu::when_done(&self.status)));
                }
                KeyCode::Char('S') => return self.switch_slow_mode(now),
                KeyCode::Char('m') => {
                    let info = self.current().filter(|_| self.view == View::Downloads);
                    return self.dialog = Some(Dialog::Menu(Menu::new(info, self.settings.as_ref())));
                }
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
            View::Settings => self.key_in_settings(key, now),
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

    fn key_in_settings(&mut self, key: KeyEvent, now: Instant) {
        if matches!(key.code, KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab) {
            return self.view = View::Downloads;
        }
        if let Some(change) = self.options.key(key, self.page_height) {
            self.change_option(change, now);
        }
    }

    fn change_option(&mut self, change: Change, now: Instant) {
        let Some(settings) = &self.settings else { return };
        match change {
            Change::None => {}
            Change::Programs => self.dialog = Some(Dialog::Programs),
            Change::Type(key) => {
                let value = key.text(settings);
                let is_nothing = matches!(value.as_str(), "none" | "off" | "unlimited");
                self.ask(About::Setting(key), if is_nothing { "" } else { &value });
            }
            Change::Turn(key, forward) => {
                let value = turned(key, settings, forward).unwrap_or_default();
                match key.patch(&value, settings) {
                    Ok(patch) => self.call(Command::Update(Box::new(patch))),
                    Err(error) => self.say(error, true, now),
                }
            }
        }
    }

    fn switch_slow_mode(&mut self, now: Instant) {
        let Some(settings) = &self.settings else { return };
        let on = !settings.slow_now;
        let limit = format::speed(settings.slow_limit);
        let by_clock = self.status.is_slow && !on && settings.slow_hours.is_on;
        self.call(Command::Update(Box::new(SettingsPatch {
            slow_now: Some(on),
            ..SettingsPatch::default()
        })));
        let text = match (on, by_clock) {
            (true, _) => format!("Slow mode: {limit} at most"),
            (false, true) => "The slow mode stays on because of its hours. The settings change them".into(),
            (false, false) => "Slow mode is off".into(),
        };
        self.say(text, false, now);
    }

    fn key_in_programs(&mut self, key: KeyEvent, now: Instant) {
        let Some(tools) = &self.tools else {
            return self.dialog = None;
        };
        let can_get = tools.is_supported && tools.progress.is_none() && tools.download_size > 0;
        let has_own = tools.tools.iter().any(|tool| tool.origin == ldm_ipc::types::ToolOrigin::Own);
        match key.code {
            KeyCode::Enter | KeyCode::Char('g') if can_get => self.ask_tools(ToolsAsk::Get, now),
            KeyCode::Char('d') if has_own || tools.progress.is_some() => {
                let text =
                    "The programs that were fetched for videos are deleted. Those of your system stay.";
                let choices = vec![
                    ConfirmChoice { key: 'y', label: "Delete", act: ConfirmAct::RemoveTools },
                    ConfirmChoice { key: 'n', label: "Keep", act: ConfirmAct::Nothing },
                ];
                self.confirm_first("Delete the programs?", text.into(), choices, 1);
            }
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.dialog = None,
            _ => {}
        }
    }

    fn menu_done(&mut self, choice: menu::Choice, now: Instant) {
        match choice {
            menu::Choice::None => {}
            menu::Choice::Close => self.dialog = None,
            menu::Choice::Act(act) => {
                self.dialog = None;
                match act {
                    Act::Call(command) => self.call(command),
                    Act::Press(key) => {
                        let event = KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE);
                        // Space is about the download here, also while its files are shown.
                        if menu::GENERAL.contains(key) {
                            self.key_in_view(event, now);
                        } else {
                            self.key_on_download(event, now);
                        }
                    }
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
                } else if self.category.is_some() {
                    self.category = None;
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
            KeyCode::Char('t') => self.next_category(now),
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
                self.ask(About::Limit(id), &text);
            }
            KeyCode::Char('n') => self.ask(About::Rename(id), &clean(&info.filename)),
            KeyCode::Char('M') => self.ask(About::Move(id), &super::form::display(&info.directory)),
            KeyCode::Char('@') if is_unfinished(info) || info.state.can_resume() => {
                self.ask(About::StartAt(id), "");
            }
            KeyCode::Char('!') if is_planned(info) || info.state.can_resume() => {
                self.call(Command::Resume(id));
            }
            KeyCode::Char('!') if info.state == DownloadState::Queued => {
                self.say("It waits for others to end. + gives it a higher priority", false, now);
            }
            KeyCode::Char('<') => self.move_in_queue(info, QueueMove::Earlier, now),
            KeyCode::Char('>') => self.move_in_queue(info, QueueMove::Later, now),
            KeyCode::Char('b') if info.awaits_link => self.call(Command::AwaitLink(id, false)),
            KeyCode::Char('b') if info.needs_new_link => {
                self.call(Command::AwaitLink(id, true));
                match info.page.as_ref().filter(|page| is_web_page(page)) {
                    Some(page) => self.orders.push(Order::Browse(page.clone())),
                    None => self.say("Click the download on its page in the browser", false, now),
                }
            }
            KeyCode::Char('L') if info.state == DownloadState::Failed => self.ask(About::NewLink(id), ""),
            KeyCode::Char('v') if info.is_page => {
                self.open_form(std::slice::from_ref(&info.url));
                self.with_form(|form| {
                    form.look_for_video();
                    Outcome::Stay
                });
            }
            KeyCode::Char('u') if info.unpacked.is_some() => {
                self.orders.push(Order::Open(info.unpacked.clone().into_iter().collect()));
            }
            KeyCode::Char('u') if can_unpack(info) => {
                self.call(Command::Unpack(id));
            }
            // Of an unpacked archive, the folder may be all that is left.
            KeyCode::Char('o') if info.state.has_file() => {
                let places = std::iter::once(info.path()).chain(info.unpacked.clone());
                self.orders.push(Order::Open(places.collect()));
            }
            KeyCode::Char('o') => self.say("The file is not complete yet", false, now),
            KeyCode::Char('O') => self.orders.push(Order::Open(vec![info.directory.clone()])),
            KeyCode::Char('y') if !info.url.is_empty() => {
                self.orders.push(Order::Copy(info.url.clone()));
                self.say("Link sent to the clipboard, if this terminal allows it", false, now);
            }
            _ => {}
        }
    }

    fn move_in_queue(&mut self, info: &DownloadInfo, to: QueueMove, now: Instant) {
        if info.state == DownloadState::Queued {
            self.call(Command::Queue(info.id, to));
            let text = if to == QueueMove::Earlier { "Starts earlier" } else { "Starts later" };
            self.say(format!("{text} than before"), false, now);
        } else {
            self.say("Only downloads that wait have a place in the queue", false, now);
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

    fn set_category(&mut self, category: Option<String>) {
        self.category = category;
        self.position = 0;
        self.settle();
    }

    fn next_category(&mut self, now: Instant) {
        let used: Vec<String> =
            self.used_categories().into_iter().map(|(_, category, _)| category.id.clone()).collect();
        if used.is_empty() {
            return self.say("There are no types to choose from yet", false, now);
        }
        let next = match &self.category {
            None => 0,
            Some(id) => used.iter().position(|other| other == id).map_or(0, |index| index + 1),
        };
        self.set_category(used.get(next).cloned());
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

    fn ask(&mut self, about: About, text: &str) {
        self.dialog = Some(Dialog::Ask(Ask::new(about, text)));
    }

    fn confirm_first(
        &mut self,
        title: &'static str,
        text: String,
        choices: Vec<ConfirmChoice>,
        selected: usize,
    ) {
        self.dialog = Some(Dialog::Confirm(Confirm { title, text, choices, selected, behind: None }));
    }

    fn ask_to_remove(&mut self, info: &DownloadInfo) {
        let id = info.id;
        let name = clean(&info.filename);
        let remove = |key, label, delete_file| ConfirmChoice {
            key,
            label,
            act: ConfirmAct::Call(Command::Remove { id, delete_file }),
        };
        let keep = ConfirmChoice { key: 'n', label: "Keep", act: ConfirmAct::Nothing };
        if info.state.has_file() {
            let text = match info.state {
                DownloadState::Seeding => format!("“{name}” is then no longer sent to others."),
                _ => format!("“{name}” disappears from the list."),
            };
            let choices =
                vec![remove('y', "Remove", false), remove('f', "Remove and delete file", true), keep];
            self.confirm_first("Remove download?", text, choices, 0);
        } else if info.state == DownloadState::Cancelled || info.downloaded == 0 {
            let text = format!("“{name}” disappears from the list.");
            self.confirm_first("Remove download?", text, vec![remove('y', "Remove", false), keep], 0);
        } else {
            let text = format!("“{name}” is not finished. The part downloaded so far will be deleted.");
            self.confirm_first("Remove download?", text, vec![remove('y', "Remove", false), keep], 1);
        }
    }

    fn ask_to_cancel(&mut self, info: &DownloadInfo) {
        if info.downloaded == 0 {
            return self.call(Command::Cancel(info.id));
        }
        let text = format!("The part of “{}” downloaded so far will be deleted.", clean(&info.filename));
        let choices = vec![
            ConfirmChoice {
                key: 'y',
                label: "Cancel download",
                act: ConfirmAct::Call(Command::Cancel(info.id)),
            },
            ConfirmChoice { key: 'n', label: "Keep", act: ConfirmAct::Nothing },
        ];
        self.confirm_first("Cancel download?", text, choices, 1);
    }

    fn clear_finished(&mut self, now: Instant) {
        // Retrying a failed one continues where it stopped.
        let has_part = |info: &DownloadInfo| info.state == DownloadState::Failed && info.downloaded > 0;
        if self.count(Filter::Finished) == 0 {
            self.say("There is nothing finished to clear", false, now);
        } else if self.downloads.iter().any(has_part) {
            let text = "Some failed downloads could still be continued. The parts downloaded so far will be deleted.";
            let choices = vec![
                ConfirmChoice { key: 'y', label: "Clear", act: ConfirmAct::Call(Command::ClearFinished) },
                ConfirmChoice { key: 'n', label: "Keep", act: ConfirmAct::Nothing },
            ];
            self.confirm_first("Clear failed downloads too?", text.into(), choices, 1);
        } else {
            self.call(Command::ClearFinished);
            self.say("Cleared the finished downloads. The files stay", false, now);
        }
    }

    fn key_in_confirm(&mut self, key: KeyEvent, now: Instant) {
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
                self.confirm(selected, now);
            }
            KeyCode::Esc | KeyCode::Char('q') => {
                self.dialog = confirm.behind.take().map(Dialog::Add);
            }
            KeyCode::Char(c) => {
                if let Some(index) = confirm.choices.iter().position(|choice| choice.key == c) {
                    self.confirm(index, now);
                }
            }
            _ => {}
        }
    }

    fn confirm(&mut self, index: usize, now: Instant) {
        let Some(Dialog::Confirm(mut confirm)) = self.dialog.take() else { return };
        self.dialog = confirm.behind.take().map(Dialog::Add);
        match confirm.choices.swap_remove(index).act {
            ConfirmAct::Nothing => {}
            ConfirmAct::Call(command) => self.call(command),
            ConfirmAct::AddAgain(requests) => {
                let again = |request| AddRequest { if_known: IfKnown::Add, ..request };
                self.start_adding(requests.into_iter().map(again).collect(), now);
            }
            ConfirmAct::RemoveTools => {
                self.dialog = Some(Dialog::Programs);
                self.ask_tools(ToolsAsk::Remove, now);
            }
        }
    }

    // Adding

    fn open_form(&mut self, links: &[String]) {
        if let Some(Dialog::Add(form)) = &mut self.dialog {
            form.add_links(links);
            return self.carry_out_wants();
        }
        match &self.settings {
            Some(settings) if self.connection == Connection::Connected => {
                self.dialog = Some(Dialog::Add(Box::new(AddForm::new(settings, links))));
                self.carry_out_wants();
            }
            _ => self.waiting_links.extend_from_slice(links),
        }
    }

    fn with_form(&mut self, change: impl FnOnce(&mut AddForm) -> Outcome) {
        if let Some(Dialog::Add(form)) = &mut self.dialog {
            let outcome = change(form);
            self.form_done(outcome);
            self.needs_drawing(Dirty::Now);
        }
    }

    fn carry_out_wants(&mut self) {
        let Some(Dialog::Add(form)) = &mut self.dialog else { return };
        for want in std::mem::take(&mut form.wants) {
            self.orders.push(match want {
                Want::ReadLinks(lines) => Order::ReadLinks(lines),
                Want::Media(url) => Order::LookAtVideo(url),
                Want::Tools => Order::Tools(ToolsAsk::Show),
                Want::GetTools => Order::Tools(ToolsAsk::Get),
            });
        }
    }

    fn form_done(&mut self, outcome: Outcome) {
        self.carry_out_wants();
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
                self.adding = Some(Adding::new(unless_known(requests)));
                self.add_next();
            }
        }
    }

    /// Without a form that waits for the end.
    fn start_adding(&mut self, requests: Vec<AddRequest>, now: Instant) {
        if let Some(adding) = &mut self.adding {
            adding.total += requests.len();
            return adding.waiting.extend(requests);
        }
        if requests.len() > 1 {
            self.say(format!("Adding {} downloads…", requests.len()), false, now);
        }
        self.adding = Some(Adding::new(requests));
        self.add_next();
    }

    /// Returns whether there was another one.
    fn add_next(&mut self) -> bool {
        let Some(adding) = &mut self.adding else { return false };
        let Some(request) = adding.waiting.pop_front() else { return false };
        let done = adding.total - adding.waiting.len();
        if let Some(Dialog::Add(form)) = &mut self.dialog
            && adding.total > 1
        {
            form.progress = format!("{done} of {}", adding.total);
        }
        adding.current = Some(request.clone());
        self.orders.push(Order::Add(Box::new(request)));
        true
    }

    fn added(&mut self, result: Result<Box<DownloadInfo>, Refusal>, now: Instant) {
        let Some(adding) = &mut self.adding else { return };
        self.dirty = self.dirty.max(Dirty::Soon);
        let request = adding.current.take();
        match (result, request) {
            (Ok(info), _) => adding.added.push(*info),
            (Err(refusal), Some(request)) if refusal.code == error_code::KNOWN => adding.known.push(request),
            (Err(refusal), request) => {
                let link = request.map(|request| request.url).filter(|url| !url.is_empty());
                adding.failures.push((link.unwrap_or_else(|| "The torrent file".into()), refusal.message));
            }
        }
        if self.add_next() {
            return;
        }
        let Some(adding) = self.adding.take() else { return };
        self.needs_drawing(Dirty::Now);
        match adding.added.as_slice() {
            [] => {}
            [info] => {
                let name = clean(&info.filename);
                let text = match is_planned(info) {
                    true => format!("Added {name}. {}, ! starts it now", clean(&info.text.status)),
                    false => format!("Added {name}"),
                };
                self.say(text, false, now);
            }
            added => self.say(format!("Added {} downloads", added.len()), false, now),
        }
        // Its event comes over another connection, so it may not be in the list yet.
        if let Some(info) = adding.added.last() {
            self.to_reveal = Some(info.id);
        }
        self.settle();

        if adding.failures.is_empty() {
            if matches!(self.dialog, Some(Dialog::Add(_))) {
                self.dialog = None;
            }
        } else {
            self.show_failures(&adding, now);
        }
        if !adding.known.is_empty() {
            self.ask_about_known(adding.known);
        }
    }

    fn show_failures(&mut self, adding: &Adding, now: Instant) {
        let text = describe_failures(adding.total, &adding.failures);
        let Some(Dialog::Add(form)) = &mut self.dialog else {
            let text = match adding.total {
                1 => adding.failures[0].1.clone(),
                total => {
                    let (count, reason) = (adding.failures.len(), &adding.failures[0].1);
                    format!("{count} of {total} could not be added. {reason}")
                }
            };
            return self.say(text, true, now);
        };
        form.is_busy = false;
        form.progress.clear();
        form.stage = Stage::Form;
        form.focus = Field::Links;
        if adding.failures.len() < adding.total {
            let left: Vec<String> = adding.failures.iter().map(|(link, _)| link.clone()).collect();
            form.links = Input::multiline("");
            form.add_links(&left);
        }
        form.error = Some(text);
        self.carry_out_wants();
    }

    fn ask_about_known(&mut self, known: Vec<AddRequest>) {
        let text = match known.as_slice() {
            [request] => {
                format!("{} is in the list already. Download it again?", clean(&mask(&request.url)))
            }
            several => format!("{} of these links are in the list already.", several.len()),
        };
        let behind = match self.dialog.take() {
            Some(Dialog::Add(form)) => Some(form),
            _ => None,
        };
        let choices = vec![
            ConfirmChoice { key: 'y', label: "Download again", act: ConfirmAct::AddAgain(known) },
            ConfirmChoice { key: 'n', label: "Skip", act: ConfirmAct::Nothing },
        ];
        let title = "Already in the list";
        self.dialog = Some(Dialog::Confirm(Confirm { title, text, choices, selected: 1, behind }));
    }
}

impl Adding {
    fn new(requests: Vec<AddRequest>) -> Self {
        Self { total: requests.len(), waiting: requests.into(), ..Self::default() }
    }
}

/// What is in the list already comes back, so that it can be asked about.
fn unless_known(requests: Vec<AddRequest>) -> Vec<AddRequest> {
    requests.into_iter().map(|request| AddRequest { if_known: IfKnown::Refuse, ..request }).collect()
}

/// A key that helps, for a download that needs somebody.
pub fn remedy(info: &DownloadInfo) -> Option<(char, &'static str)> {
    if info.unpacked.is_some() {
        return Some(('u', "Open the folder"));
    }
    Some(match advice::on(info)? {
        Advice::NewLink => ('b', "New link"),
        Advice::ClickInBrowser => ('b', "Stop waiting"),
        Advice::LookForVideo => ('v', "Look for a video"),
        Advice::Unpack => ('u', "Unpack"),
        Advice::StartNow => ('!', "Start now"),
        Advice::OtherFolder => ('M', "Other folder"),
        Advice::Proxy | Advice::Programs => (',', "Settings"),
        Advice::Login(_) | Advice::BrowserLogin | Advice::TryAgain => return None,
    })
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
