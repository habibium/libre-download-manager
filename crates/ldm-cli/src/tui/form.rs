//! The form that adds downloads, and the choice of files, links and videos.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ldm_ipc::types::{
    AddRequest, Link, LinkKind, MediaPreview, MediaTools, Priority, Settings, TorrentPreview, format,
};
use ratatui_core::layout::{Position, Rect};
use ratatui_core::style::Modifier;

use super::app::Click;
use super::canvas::Canvas;
use super::engine::Refusal;
use super::files::{self, FileList, scrolled};
use super::input::Input;
use super::picks::{Pick, Picks};
use super::video::{Failed, Found, Video, as_in_settings, can_get, lacks};
use crate::add::with_source;
use crate::links::{kind_name, name};
use crate::look::Ink;
use crate::output::{clean, priority_name, wrap};
use crate::secret::mask;
use crate::torrent::{self, Source, is_torrent_link};
use crate::video::{about, file_name};
use crate::{calendar, links};

const LABEL: u16 = 14;
const LINK_LINES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Links,
    /// What the links are. Only to be read.
    Note,
    LookForVideo,
    GetTools,
    /// Which of many links.
    Chosen,
    Quality,
    Compatible,
    Subtitles,
    Entries,
    Folder,
    Name,
    Priority,
    More,
    Connections,
    Limit,
    Checksum,
    Mirrors,
    StartAt,
    /// A new folder in the folder.
    Inside,
    Unpack,
    Paused,
    Add,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Links,
    Subtitles,
    Entries,
}

#[derive(Debug)]
pub enum Stage {
    Form,
    Files(Box<Choice>),
    List(List),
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

/// What the form has to know from the engine.
#[derive(Debug, PartialEq)]
pub enum Want {
    ReadLinks(Vec<String>),
    Media(String),
    Tools,
    GetTools,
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
    start_at: Input,
    inside: Input,
    /// The title of a playlist, which leaves together with it.
    suggested: String,
    unpack: bool,
    paused: bool,
    pub focus: Field,
    pub error: Option<String>,
    pub is_busy: bool,
    /// How far adding is, if it takes a while.
    pub progress: String,
    pub stage: Stage,
    pub wants: Vec<Want>,
    settings: Box<Settings>,
    /// The lines that the engine has last been asked about.
    asked: Vec<String>,
    /// What it has said last, and to which lines. That stays until the next answer, so that nothing jumps
    /// while somebody types.
    read: Vec<Vec<Link>>,
    read_for: Vec<String>,
    /// If there is more than one.
    chosen: Picks,
    video: Video,
    tools: Option<MediaTools>,
    /// Enter was pressed before all of this was known.
    submits: bool,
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
pub fn display(path: &std::path::Path) -> String {
    match std::env::home_dir().and_then(|home| path.strip_prefix(home).ok().map(PathBuf::from)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

pub fn expand(text: &str) -> PathBuf {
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
        ["http://", "https://", "ftp://", "ftps://", "magnet:"].iter().any(|start| lower.starts_with(start))
    };
    lines(&text.split_whitespace().filter(is_link).collect::<Vec<_>>().join("\n"))
}

impl AddForm {
    pub fn new(settings: &Settings, links: &[String]) -> Self {
        let defaults = (display(&settings.download_dir), settings.connections.to_string());
        let mut form = Self {
            links: Input::multiline(&links.join("\n")),
            folder: Input::new(&defaults.0),
            name: Input::default(),
            priority: Priority::Normal,
            more: false,
            connections: Input::new(&defaults.1),
            limit: Input::default(),
            checksum: Input::default(),
            mirrors: Input::default(),
            start_at: Input::default(),
            inside: Input::default(),
            suggested: String::new(),
            unpack: settings.unpack,
            paused: false,
            focus: Field::Links,
            error: None,
            is_busy: false,
            progress: String::new(),
            stage: Stage::Form,
            wants: Vec::new(),
            settings: Box::new(settings.clone()),
            asked: Vec::new(),
            read: Vec::new(),
            read_for: Vec::new(),
            chosen: Picks::default(),
            video: Video::None,
            tools: None,
            submits: false,
            defaults,
            offset: 0,
        };
        form.look_at_links();
        form
    }

    /// Appends to what is already there.
    pub fn add_links(&mut self, links: &[String]) {
        let mut all = lines(&self.links.text);
        all.extend(links.iter().filter(|link| !all.contains(link)).cloned().collect::<Vec<_>>());
        self.links.set(&all.join("\n"));
        self.error = None;
        self.look_at_links();
    }

    // What the links are

    fn look_at_links(&mut self) {
        let lines = lines(&self.links.text);
        if lines == self.asked {
            return;
        }
        self.asked = lines;
        if self.asked.is_empty() {
            (self.read, self.read_for) = (Vec::new(), Vec::new());
            self.forget_video();
            self.chosen = Picks::default();
        } else {
            self.wants.push(Want::ReadLinks(self.asked.clone()));
        }
    }

    /// `found` has the links in each line; none for what the engine cannot make sense of.
    pub fn links_read(&mut self, lines: &[String], found: Vec<Vec<Link>>) -> Outcome {
        if lines != self.asked || self.is_read() {
            return Outcome::Stay;
        }
        let pick =
            |link: &Link| Pick { name: name(link), note: kind_name(link, &self.settings), is_chosen: true };
        self.chosen = Picks::new(found.iter().flatten().map(pick).collect());
        (self.read, self.read_for) = (found, lines.to_vec());
        match self.single() {
            Some(link) if self.is_about(&link.url) => {}
            Some(link) if link.kind == LinkKind::Media => self.look(link.url.clone()),
            _ => self.forget_video(),
        }
        self.submit_again()
    }

    fn is_read(&self) -> bool {
        self.read_for == self.asked
    }

    /// The only link, as far as it was read.
    fn single(&self) -> Option<&Link> {
        match self.read.as_slice() {
            [links] if links.len() == 1 => links.first(),
            _ => None,
        }
    }

    fn is_about(&self, url: &str) -> bool {
        let looked_at = match &self.video {
            Video::None => return false,
            Video::Looking(url) => url,
            Video::Failed(failed) => &failed.url,
            Video::Found(found) => &found.url,
        };
        looked_at == url || self.asked.first() == Some(looked_at)
    }

    fn forget_video(&mut self) {
        self.video = Video::None;
        let suggested = std::mem::take(&mut self.suggested);
        if !suggested.is_empty() && self.inside.text == suggested {
            self.inside = Input::default();
        }
    }

    fn look(&mut self, url: String) {
        self.forget_video();
        self.wants.extend([Want::Media(url.clone()), Want::Tools]);
        self.video = Video::Looking(url);
    }

    /// Although the address does not look like one.
    pub fn look_for_video(&mut self) {
        let url = self.single().map(|link| link.url.clone()).or_else(|| self.asked.first().cloned());
        if let Some(url) = url {
            self.error = None;
            self.look(url);
            self.focus = Field::Links;
        }
    }

    pub fn looked_at(&mut self, url: &str, answer: Result<Box<MediaPreview>, Refusal>) -> Outcome {
        if !matches!(&self.video, Video::Looking(asked) if asked == url) {
            return Outcome::Stay;
        }
        let url = url.to_owned();
        match answer {
            Ok(preview) => {
                let found = Found::new(url, *preview, &self.settings.media);
                if found.is_list() {
                    if self.inside.text.trim().is_empty() {
                        self.suggested = file_name(&found.preview.title).unwrap_or_default();
                        self.inside = Input::new(&self.suggested);
                    }
                    // Somebody has to see first how many there are.
                    self.submits = false;
                }
                self.video = Video::Found(Box::new(found));
            }
            Err(refusal) => {
                self.submits = false;
                self.video = Video::Failed(Failed::new(url, refusal));
            }
        }
        if !self.fields().contains(&self.focus) {
            self.focus = Field::Links;
        }
        self.submit_again()
    }

    pub fn set_tools(&mut self, tools: &MediaTools) {
        let is_there = tools.is_ready && tools.progress.is_none();
        self.tools = Some(tools.clone());
        if let Video::Failed(failed) = &self.video
            && failed.needs_tools
            && is_there
        {
            let url = failed.url.clone();
            self.look(url);
        }
        if !self.fields().contains(&self.focus) {
            self.focus = Field::Links;
        }
    }

    /// Somebody can see how far they are.
    pub fn shows_tools(&self) -> bool {
        !matches!(self.video, Video::None)
    }

    fn submit_again(&mut self) -> Outcome {
        if std::mem::take(&mut self.submits) { self.submit() } else { Outcome::Stay }
    }

    fn found(&self) -> Option<&Found> {
        if let Video::Found(found) = &self.video { Some(found) } else { None }
    }

    /// How many links there are, with those that patterns stand for.
    fn count(&self) -> usize {
        self.read.iter().map(|links| links.len().max(1)).sum()
    }

    // Fields

    fn fields(&self) -> Vec<Field> {
        self.rows_in_order().into_iter().filter(|field| *field != Field::Note).collect()
    }

    fn rows_in_order(&self) -> Vec<Field> {
        let mut fields = vec![Field::Links, Field::Note];
        // One name cannot fit several files.
        let is_single = self.count() <= 1;
        let needs_tools = matches!(&self.video, Video::Failed(failed) if failed.needs_tools);
        if (needs_tools || self.found().is_some()) && can_get(self.tools.as_ref()) {
            fields.push(Field::GetTools);
        }
        if self.single().is_some_and(may_hold_video) && matches!(self.video, Video::None) {
            fields.push(Field::LookForVideo);
        }
        if self.chosen.len() > 1 {
            fields.push(Field::Chosen);
        }
        let found = self.found();
        if let Some(found) = found {
            fields.push(Field::Quality);
            if found.has_picture() {
                fields.push(Field::Compatible);
            }
            if found.has_subtitles() {
                fields.push(Field::Subtitles);
            }
            if found.is_list() {
                fields.push(Field::Entries);
            }
        }
        fields.push(Field::Folder);
        if is_single && !found.is_some_and(Found::is_list) {
            fields.push(Field::Name);
        }
        fields.extend([Field::Priority, Field::More]);
        if self.more {
            fields.extend([Field::Connections, Field::Limit]);
            if is_single && found.is_none() {
                fields.extend([Field::Checksum, Field::Mirrors]);
            }
            fields.extend([Field::StartAt, Field::Inside]);
            if found.is_none() {
                fields.push(Field::Unpack);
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
            Field::StartAt => Some(&mut self.start_at),
            Field::Inside => Some(&mut self.inside),
            _ => None,
        }
    }

    fn step(&mut self, forward: bool) {
        let fields = self.fields();
        let at = fields.iter().position(|field| *field == self.focus).unwrap_or(0);
        let next = if forward { at + 1 } else { at + fields.len() - 1 };
        self.focus = fields[next % fields.len()];
    }

    pub fn paste(&mut self, text: &str) {
        if self.is_busy || !matches!(self.stage, Stage::Form) {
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
        self.look_at_links();
    }

    pub fn click(&mut self, field: Field) -> Outcome {
        if self.is_busy {
            return Outcome::Stay;
        }
        self.focus = field;
        if self.input().is_some() { Outcome::Stay } else { self.activate() }
    }

    /// A line of the list that is open.
    pub fn click_file(&mut self, index: usize) {
        if let Some(list) = self.open_list() {
            return list.click(index);
        }
        if let Stage::Files(choice) = &mut self.stage
            && let Some(Ok(preview)) = &mut choice.answer
        {
            choice.list.cursor = index;
            choice.list.toggle(&mut preview.files);
        }
    }

    fn open_list(&mut self) -> Option<&mut Picks> {
        let Stage::List(list) = self.stage else { return None };
        match (list, &mut self.video) {
            (List::Links, _) => Some(&mut self.chosen),
            (List::Subtitles, Video::Found(found)) => Some(&mut found.subtitles),
            (List::Entries, Video::Found(found)) => Some(&mut found.entries),
            _ => None,
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Outcome {
        if self.is_busy {
            return if key.code == KeyCode::Esc { Outcome::Close } else { Outcome::Stay };
        }
        self.submits = false;
        match self.stage {
            Stage::Files(_) => return self.key_in_files(key),
            Stage::List(_) => {
                let belongs = self.open_list().is_some_and(|list| list.key(key));
                if !belongs && matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Tab) {
                    self.stage = Stage::Form;
                    // Another Enter goes on instead of opening the list again.
                    self.step(true);
                }
                return Outcome::Stay;
            }
            Stage::Form => {}
        }
        self.error = None;
        if self.input().is_some_and(|input| input.key(key)) {
            self.look_at_links();
            return Outcome::Stay;
        }
        match key.code {
            KeyCode::Esc => return Outcome::Close,
            KeyCode::Enter if self.opens() => return self.activate(),
            KeyCode::Enter => return self.submit(),
            KeyCode::Char('s') if key.modifiers == KeyModifiers::CONTROL => return self.submit(),
            KeyCode::Tab | KeyCode::Down => self.step(true),
            KeyCode::BackTab | KeyCode::Up => self.step(false),
            KeyCode::Char(' ') => return self.activate(),
            KeyCode::Left | KeyCode::Right if matches!(self.focus, Field::Add | Field::Cancel) => {
                self.focus = if self.focus == Field::Add { Field::Cancel } else { Field::Add };
            }
            KeyCode::Right | KeyCode::Char('+') => self.turn(true),
            KeyCode::Left | KeyCode::Char('-') => self.turn(false),
            _ => {}
        }
        Outcome::Stay
    }

    /// Enter does something else here than to add.
    fn opens(&self) -> bool {
        matches!(
            self.focus,
            Field::More
                | Field::Cancel
                | Field::LookForVideo
                | Field::GetTools
                | Field::Chosen
                | Field::Subtitles
                | Field::Entries
        )
    }

    /// Values that change with the arrow keys.
    fn turn(&mut self, forward: bool) {
        match (self.focus, &mut self.video) {
            (Field::Priority, _) => self.change_priority(forward),
            (Field::Quality, Video::Found(found)) => found.change_quality(forward),
            _ => {}
        }
    }

    fn activate(&mut self) -> Outcome {
        match self.focus {
            Field::More => self.more = !self.more,
            Field::Paused => self.paused = !self.paused,
            Field::Unpack => self.unpack = !self.unpack,
            Field::Priority | Field::Quality => self.turn(true),
            Field::Compatible => {
                if let Video::Found(found) = &mut self.video {
                    found.is_compatible = !found.is_compatible;
                }
            }
            Field::Chosen => self.stage = Stage::List(List::Links),
            Field::Subtitles => self.stage = Stage::List(List::Subtitles),
            Field::Entries => self.stage = Stage::List(List::Entries),
            Field::LookForVideo => self.look_for_video(),
            Field::GetTools => {
                self.wants.push(Want::GetTools);
                self.focus = Field::Links;
            }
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

    // Adding

    fn refuse(&mut self, field: Field, message: impl Into<String>) -> Outcome {
        self.error = Some(message.into());
        self.focus = field;
        if !self.fields().contains(&field) {
            self.more = true;
        }
        Outcome::Stay
    }

    fn submit(&mut self) -> Outcome {
        self.look_at_links();
        if self.asked.is_empty() {
            return self.refuse(Field::Links, "Type or paste a link first.");
        }
        if !self.is_read() || matches!(self.video, Video::Looking(_)) {
            self.submits = true;
            return Outcome::Stay;
        }
        if matches!(&self.video, Video::Failed(failed) if failed.needs_tools) {
            let field = if self.fields().contains(&Field::GetTools) { Field::GetTools } else { Field::Links };
            return self.refuse(field, "Without these programs, there is no video.");
        }
        let template = match self.template() {
            Ok(template) => template,
            Err((field, message)) => return self.refuse(field, message),
        };
        let mut requests = match self.requests(&template) {
            Ok(requests) => requests,
            Err((field, message)) => return self.refuse(field, message),
        };
        let first = &requests[0];
        let is_torrent = first.torrent.is_some() || first.media.is_none() && is_torrent_link(&first.url);
        if requests.len() == 1 && is_torrent {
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

    /// Everything but the links.
    fn template(&self) -> Result<AddRequest, (Field, String)> {
        let fields = self.rows_in_order();
        let text = |field: Field, input: &Input| {
            // What is not visible is hidden because it has no meaning, but for the folder of a playlist.
            let counts = !self.more || field == Field::Inside || fields.contains(&field);
            Some(input.text.trim().to_owned()).filter(|text| counts && !text.is_empty())
        };
        let is_single = self.count() <= 1;
        let mut request = AddRequest {
            directory: text(Field::Folder, &self.folder)
                .filter(|folder| *folder != self.defaults.0)
                .map(|folder| expand(&folder)),
            filename: text(Field::Name, &self.name).filter(|_| fields.contains(&Field::Name)),
            folder: text(Field::Inside, &self.inside),
            priority: self.priority,
            start_paused: self.paused,
            unpack: (self.unpack != self.settings.unpack).then_some(self.unpack),
            ..AddRequest::default()
        };
        if let Some(folder) = &request.directory
            && !folder.is_absolute()
        {
            return Err((Field::Folder, "The folder has to start with / or ~.".into()));
        }
        if let Some(number) = text(Field::Connections, &self.connections).filter(|n| *n != self.defaults.1) {
            match number.parse() {
                Ok(number) if (1..=Settings::MAX_CONNECTIONS).contains(&number) => {
                    request.connections = Some(number);
                }
                _ => {
                    let message = format!("Connections go from 1 to {}.", Settings::MAX_CONNECTIONS);
                    return Err((Field::Connections, message));
                }
            }
        }
        if let Some(limit) = text(Field::Limit, &self.limit) {
            let limit = format::parse_speed(&limit);
            request.speed_limit =
                limit.ok_or((Field::Limit, "Type a speed such as 500k or 1.5M.".to_owned()))?;
        }
        if let Some(time) = text(Field::StartAt, &self.start_at) {
            let time = calendar::parse_moment(&time, calendar::now());
            request.start_at = Some(time.map_err(|message| (Field::StartAt, message))?);
        }
        if is_single && self.found().is_none() {
            if let Some(sum) = text(Field::Checksum, &self.checksum) {
                let sum = torrent::checksum(&sum).map_err(|message| (Field::Checksum, message))?;
                request.checksum = Some(sum);
            }
            request.mirrors = self.mirrors.text.split_whitespace().map(str::to_owned).collect();
        }
        Ok(request)
    }

    /// At least one.
    fn requests(&self, template: &AddRequest) -> Result<Vec<AddRequest>, (Field, String)> {
        let media = &self.settings.media;
        if let Some(found) = self.found() {
            let requests = found.requests(template.clone(), media);
            return match requests.is_empty() {
                true => Err((Field::Entries, "Choose at least one video.".into())),
                false => Ok(requests),
            };
        }
        let chosen = self.chosen.chosen();
        let is_single = self.count() == 1;
        let mut requests = Vec::new();
        let mut number = 0;
        for (line, links) in self.asked.iter().zip(&self.read) {
            if links.is_empty() {
                // Such as the name of a file, or something that the engine explains.
                let source = torrent::source(line).map_err(|message| (Field::Links, message))?;
                requests.push(with_source(template.clone(), source));
            }
            for link in links {
                let is_chosen = is_single || chosen.contains(&number);
                number += 1;
                if !is_chosen {
                    continue;
                }
                let is_video = link.kind == LinkKind::Media && !is_single;
                requests.push(AddRequest {
                    url: link.url.clone(),
                    media: is_video.then(|| as_in_settings(media)),
                    ..template.clone()
                });
            }
        }
        if requests.is_empty() {
            return Err((Field::Chosen, "Choose at least one link.".into()));
        }
        Ok(requests)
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
            Stage::List(_) => vec![
                ("Space", "Choose", KeyCode::Char(' ')),
                ("*", "All or none", KeyCode::Char('*')),
                ("Enter", "Done", KeyCode::Enter),
            ],
            Stage::Form => {
                let is_no_video = matches!(&self.video, Video::Failed(failed) if !failed.needs_tools);
                let mut hints = vec![match self.focus {
                    Field::More => ("Enter", if self.more { "Close" } else { "Open" }, KeyCode::Enter),
                    Field::Cancel => ("Enter", "Cancel", KeyCode::Enter),
                    Field::LookForVideo => ("Enter", "Look", KeyCode::Enter),
                    Field::GetTools => ("Enter", "Get them", KeyCode::Enter),
                    Field::Chosen | Field::Subtitles | Field::Entries => ("Enter", "Choose", KeyCode::Enter),
                    _ if is_no_video => ("Enter", "Add as a file", KeyCode::Enter),
                    _ => ("Enter", "Add", KeyCode::Enter),
                }];
                match self.focus {
                    Field::Paused | Field::Unpack | Field::Compatible => {
                        hints.push(("Space", "Switch", KeyCode::Char(' ')));
                    }
                    Field::Priority | Field::Quality => hints.push(("← →", "Change", KeyCode::Right)),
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

    // Drawing

    /// What the links turned out to be.
    fn note(&self) -> Vec<(String, Ink)> {
        let plain = |text: String| vec![(text, Ink::Plain)];
        match &self.video {
            Video::Looking(_) if self.submits => {
                return plain("Looking at the page. The video is added as soon as the site answers.".into());
            }
            Video::Looking(_) => return plain("Looking at the page…".into()),
            Video::Failed(failed) => return plain(failed.text(self.tools.as_ref())),
            Video::Found(found) => {
                let title = clean(&found.preview.title);
                let title = if title.is_empty() { "Without a title".into() } else { title };
                let mut lines = vec![(title, Ink::Strong), (about(&found.preview), Ink::Faint)];
                lines.extend(lacks(self.tools.as_ref()).map(|text| (text, Ink::Plain)));
                return lines;
            }
            Video::None => {}
        }
        let links: Vec<&Link> = self.read.iter().flatten().collect();
        if links.len() < 2 {
            return Vec::new();
        }
        let mut text = format!("{} links", links.len());
        if links.len() > self.asked.len() {
            let (first, last) = (links::name(links[0]), links::name(links[links.len() - 1]));
            text.push_str(&format!(", from {first} to {last}"));
        }
        match links.iter().filter(|link| link.kind == LinkKind::Media).count() {
            0 => {}
            1 => text.push_str(". One is a video, which comes as the settings say"),
            count => text.push_str(&format!(". {count} are videos, which come as the settings say")),
        }
        plain(text)
    }

    /// Wrapped, with an empty line behind it. Nothing if there is nothing to say.
    fn note_lines(&self, width: u16) -> Vec<(String, Ink)> {
        let room = usize::from(width.saturating_sub(LABEL));
        let mut lines: Vec<(String, Ink)> = Vec::new();
        for (text, ink) in self.note() {
            // A title may be long, and what is below it matters more.
            let most = if ink == Ink::Strong { 2 } else { 4 };
            lines.extend(wrap(&text, room).into_iter().take(most).map(|line| (line, ink)));
        }
        if !lines.is_empty() {
            lines.push((String::new(), Ink::Plain));
        }
        lines
    }

    pub fn draw(&mut self, canvas: &mut Canvas<'_>, screen: Rect) {
        let width = screen.width.saturating_sub(4).min(84);
        let is_form = matches!(self.stage, Stage::Form);
        let rows = match &self.stage {
            Stage::Files(choice) => match &choice.answer {
                Some(Ok(preview)) => torrent::tree(&preview.files).len() as u16 + 5,
                _ => 0,
            },
            Stage::List(_) => self.open_list().map_or(0, |list| list.shown() as u16) + 5,
            Stage::Form => {
                self.rows(width.saturating_sub(4)).iter().map(|(_, height)| *height as u16).sum::<u16>() + 4
            }
        };
        let height = rows.max(if is_form { 12 } else { 8 }).min(screen.height);
        let area = Rect {
            x: screen.x + (screen.width - width) / 2,
            y: screen.y + (screen.height - height) / 2,
            width,
            height,
        };
        canvas.zone(screen, Click::Nothing);
        let title = match self.stage {
            Stage::Files(_) => "Choose files",
            Stage::List(List::Links) => "Choose links",
            Stage::List(List::Subtitles) => "Subtitles",
            Stage::List(List::Entries) => "Choose videos",
            Stage::Form => "Add download",
        };
        let inside = canvas.frame(area, title);
        match self.stage {
            Stage::Files(_) => self.draw_files(canvas, inside),
            Stage::List(_) => {
                let list = Rect { height: inside.height.saturating_sub(2), ..inside };
                if let Some(picks) = self.open_list() {
                    picks.draw(canvas, list);
                    let count = format!("{} of {} chosen", picks.chosen().len(), picks.len());
                    canvas.text(inside.x, inside.bottom() - 1, inside.width, &count, Ink::Plain);
                }
            }
            Stage::Form => self.draw_form(canvas, inside),
        }
    }

    /// Each field with its height.
    fn rows(&self, width: u16) -> Vec<(Field, usize)> {
        let room = usize::from(width.saturating_sub(LABEL));
        let height = |field: Field| match field {
            Field::Links => self.links.layout(room).0.len().clamp(1, LINK_LINES) + 1,
            Field::Note => self.note_lines(width).len(),
            Field::GetTools | Field::LookForVideo => 2,
            Field::More => 2,
            _ => 1,
        };
        let fields = self.rows_in_order().into_iter().filter(|field| *field != Field::Cancel);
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
            canvas.text(line.x, line.y, line.width, &format!("Adding… {}", self.progress), Ink::Accent);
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
        let has_gap = matches!(field, Field::Links | Field::GetTools | Field::LookForVideo);
        if has_gap && part + 1 == height || field == Field::More && part == 0 {
            return;
        }
        if field == Field::Note {
            if let Some((text, ink)) = self.note_lines(line.width).get(part) {
                canvas.text(line.x + LABEL, line.y, line.width.saturating_sub(LABEL), text, *ink);
            }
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
            Field::StartAt => "Start at",
            Field::Inside => "New folder",
            Field::Quality => "Quality",
            Field::Subtitles => "Subtitles",
            Field::Entries => "Videos",
            Field::Chosen => "Chosen",
            _ => "",
        };
        let ink = if is_focused { Ink::Strong } else { Ink::Plain };
        if part == 0 {
            canvas.text(line.x, line.y, LABEL - 1, label, ink);
        }
        let (x, room) = (line.x + LABEL, line.width.saturating_sub(LABEL));
        let turning = |text: &str| match look.glyphs {
            crate::look::Glyphs::Unicode => format!("‹ {text} ›"),
            _ => format!("< {text} >"),
        };
        let switch = |on: bool, text: &str| format!("{} {text}", if on { "[x]" } else { "[ ]" });
        let opening = |text: &str| format!("{text} {}", look.pick("▸", "►", ">"));
        let found = self.found();
        let shown = match field {
            Field::Priority => turning(priority_name(self.priority)),
            Field::Quality => turning(found.map_or("", Found::quality)),
            Field::Compatible => {
                switch(found.is_some_and(|found| found.is_compatible), "Plays everywhere (MP4)")
            }
            Field::Unpack => switch(self.unpack, "Unpack it if it is an archive"),
            Field::Paused => switch(self.paused, "Start paused"),
            Field::Subtitles => opening(&found.map(Found::subtitles_text).unwrap_or_default()),
            Field::Entries => opening(&found.map(Found::entries_text).unwrap_or_default()),
            Field::Chosen => opening(&format!("{} of {}", self.chosen.chosen().len(), self.chosen.len())),
            Field::GetTools => {
                let size = self.tools.as_ref().map_or(0, |tools| tools.download_size);
                format!("[ Get them, {} ]", format::size(size))
            }
            Field::LookForVideo => "[ Look for a video ]".into(),
            _ => String::new(),
        };
        if !shown.is_empty() {
            let mut style = canvas.style(ink);
            if is_focused && matches!(field, Field::GetTools | Field::LookForVideo) {
                style = style.add_modifier(Modifier::REVERSED);
            }
            canvas.styled(x, line.y, room, &shown, style);
            return;
        }
        let (input, hint) = match field {
            Field::Links => (&self.links, "Type or paste, one per line"),
            Field::Folder => (&self.folder, ""),
            Field::Name if found.is_some() => (&self.name, "Its title"),
            Field::Name => (&self.name, "As the server names it"),
            Field::Connections => (&self.connections, ""),
            Field::Limit => (&self.limit, "None. Such as 500k or 1.5M"),
            Field::Checksum => (&self.checksum, "To check the finished file"),
            Field::Mirrors => (&self.mirrors, "Other links to this file"),
            Field::StartAt => (&self.start_at, "At once. Such as 02:00 or mon 02:00"),
            Field::Inside => (&self.inside, "None. Its name, to keep these together"),
            Field::More => {
                let arrow =
                    if self.more { look.pick("▾", "▼", "-") } else { look.pick("▸", "►", "+") };
                canvas.text(line.x, line.y, line.width, &format!("{arrow} More options"), ink);
                return;
            }
            _ => return,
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

/// Pages, and the lists of pieces that players load.
fn may_hold_video(link: &Link) -> bool {
    let name = link.filename.as_deref().unwrap_or_default().to_ascii_lowercase();
    link.kind == LinkKind::Page || name.ends_with(".m3u8") || name.ends_with(".mpd")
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
    lines.extend(failures.iter().take(SHOWN).map(|(link, message)| format!("{}: {message}", mask(link))));
    if failures.len() > SHOWN {
        lines.push(format!("… and {} more", failures.len() - SHOWN));
    }
    lines.join("\n")
}
