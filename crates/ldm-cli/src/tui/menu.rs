//! Everything that can be done with a download and with all of them, for whoever does not know the keys.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ldm_ipc::types::{DownloadInfo, DownloadState, EngineStatus, QueueMove, Settings, WhenDone};
use ratatui_core::layout::Rect;
use ratatui_core::style::Modifier;

use super::app::{Click, Command, is_unfinished};
use super::canvas::Canvas;
use super::files::scrolled;
use super::view::centered;
use crate::add::is_planned;
use crate::advice::can_unpack;
use crate::look::Ink;
use crate::output::clean;

/// Keys that work in every view.
pub const GENERAL: &str = "apSw,";

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// The same as this key outside of the menu.
    Press(char),
    Call(Command),
}

#[derive(Debug, Clone)]
pub enum Item {
    Heading(String),
    Entry { label: String, act: Act },
}

#[derive(Debug)]
pub struct Menu {
    pub title: &'static str,
    items: Vec<Item>,
    cursor: usize,
    offset: usize,
}

pub enum Choice {
    None,
    Close,
    Act(Act),
}

fn press(key: char, label: impl Into<String>) -> Item {
    Item::Entry { label: label.into(), act: Act::Press(key) }
}

fn call(command: Command, label: &str) -> Item {
    Item::Entry { label: label.into(), act: Act::Call(command) }
}

/// What Space does with it.
pub fn main_action(info: &DownloadInfo) -> Option<&'static str> {
    Some(match info.state {
        DownloadState::Seeding => "Stop sending",
        state if state.can_pause() => "Pause",
        DownloadState::Paused => "Resume",
        DownloadState::Failed => "Try again",
        DownloadState::Cancelled => "Start over",
        _ => return None,
    })
}

fn of_download(info: &DownloadInfo) -> Vec<Item> {
    let id = info.id;
    let is_queued = info.state == DownloadState::Queued;
    let is_done = info.state.has_file();
    let mut items = vec![Item::Heading(clean(&info.filename))];
    let mut offer = |is_offered: bool, item: Item| {
        if is_offered {
            items.push(item);
        }
    };
    offer(main_action(info).is_some(), press(' ', main_action(info).unwrap_or_default()));
    offer(is_planned(info), press('!', "Start now"));
    offer(
        is_unfinished(info),
        press('@', if info.start_at.is_some() { "Change the time…" } else { "Start at…" }),
    );
    offer(info.needs_new_link && !info.awaits_link, press('b', "Get a new link in the browser"));
    offer(info.awaits_link, press('b', "Stop waiting for a link"));
    offer(info.state == DownloadState::Failed, press('L', "Enter a new link…"));
    offer(info.is_page, press('v', "Look for a video"));
    offer(is_done, press('o', "Open"));
    offer(info.unpacked.is_some(), press('u', "Open the unpacked folder"));
    offer(info.unpacked.is_none() && can_unpack(info), press('u', "Unpack"));
    offer(true, press('O', "Open its folder"));
    offer(is_queued, press('<', "Move up"));
    offer(is_queued, press('>', "Move down"));
    offer(is_queued, call(Command::Queue(id, QueueMove::First), "To the top"));
    offer(is_queued, call(Command::Queue(id, QueueMove::Last), "To the end"));
    offer(is_unfinished(info), press('+', "Higher priority"));
    offer(is_unfinished(info), press('-', "Lower priority"));
    offer(is_unfinished(info), press('l', "Limit the speed…"));
    offer(true, press('n', "Rename…"));
    offer(true, press('M', "Move to folder…"));
    offer(!info.url.is_empty(), press('y', "Copy the link"));
    offer(info.state.can_cancel(), press('x', "Cancel"));
    offer(true, press('d', "Remove…"));
    items
}

impl Menu {
    pub fn new(info: Option<&DownloadInfo>, settings: Option<&Settings>) -> Self {
        let is_slow = settings.is_some_and(|settings| settings.slow_now);
        let mut items = info.map(of_download).unwrap_or_default();
        items.push(Item::Heading("All downloads".into()));
        items.extend([
            press('a', "Add…"),
            press('p', "Links on a page…"),
            press('S', if is_slow { "Switch the slow mode off" } else { "Switch the slow mode on" }),
            press('w', "When everything is done…"),
            press('P', "Pause all"),
            press('R', "Resume all"),
            press('c', "Clear the finished ones"),
            press(',', "Settings"),
        ]);
        Self::with("Menu", items)
    }

    pub fn when_done(status: &EngineStatus) -> Self {
        let choice = |action, label: &str| {
            let mark = if status.when_done == action { "[x] " } else { "[ ] " };
            call(Command::WhenDone(action), &format!("{mark}{label}"))
        };
        Self::with(
            "When everything is done",
            vec![
                choice(WhenDone::Nothing, "Nothing"),
                choice(WhenDone::Sleep, "Sleep"),
                choice(WhenDone::ShutDown, "Shut down"),
            ],
        )
    }

    fn with(title: &'static str, items: Vec<Item>) -> Self {
        let mut menu = Self { title, items, cursor: 0, offset: 0 };
        menu.skip_heading(true);
        menu
    }

    fn skip_heading(&mut self, down: bool) {
        let is_entry = |index: &usize| matches!(self.items.get(*index), Some(Item::Entry { .. }));
        let next = match down {
            true => (self.cursor..self.items.len()).find(is_entry),
            false => (0..=self.cursor).rev().find(is_entry),
        };
        let any = || (0..self.items.len()).find(|index| is_entry(index));
        self.cursor = next.or_else(any).unwrap_or(0);
    }

    pub fn key(&mut self, key: KeyEvent) -> Choice {
        let last = self.items.len().saturating_sub(1);
        let (target, down) = match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'm') => return Choice::Close,
            KeyCode::Enter => return self.choose(self.cursor),
            KeyCode::Up | KeyCode::Char('k') => (self.cursor.saturating_sub(1), false),
            KeyCode::Down | KeyCode::Char('j') => ((self.cursor + 1).min(last), true),
            KeyCode::PageUp => (self.cursor.saturating_sub(8), false),
            KeyCode::PageDown => ((self.cursor + 8).min(last), true),
            KeyCode::Home => (0, true),
            KeyCode::End => (last, false),
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                let mut acts = self.items.iter().filter_map(|item| match item {
                    Item::Entry { act, .. } => Some(act),
                    Item::Heading(_) => None,
                });
                return acts.find(|act| **act == Act::Press(c)).cloned().map_or(Choice::None, Choice::Act);
            }
            _ => return Choice::None,
        };
        self.cursor = target;
        self.skip_heading(down);
        Choice::None
    }

    pub fn choose(&self, index: usize) -> Choice {
        match self.items.get(index) {
            Some(Item::Entry { act, .. }) => Choice::Act(act.clone()),
            _ => Choice::None,
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas<'_>, screen: Rect) {
        let inside = canvas.frame(centered(screen, 48, self.items.len() as u16 + 2), self.title);
        let height = usize::from(inside.height);
        // The heading above the first entry comes along.
        let first = if self.cursor <= 1 { 0 } else { self.cursor };
        self.offset = scrolled(self.offset, first, height, self.items.len());
        canvas.scrollbar(inside, self.offset, self.items.len());
        let shown = self.items.iter().enumerate().skip(self.offset);
        for (y, (index, item)) in (inside.y..inside.bottom()).zip(shown) {
            let line = Rect { y, height: 1, width: inside.width.saturating_sub(2), ..inside };
            match item {
                Item::Heading(title) => {
                    let style = canvas.style(Ink::Strong);
                    canvas.name(line.x, y, line.width, title, style);
                }
                Item::Entry { label, act } => {
                    canvas.zone(line, Click::Choice(index));
                    let mut style = canvas.style(Ink::Plain);
                    if index == self.cursor {
                        style = style.add_modifier(Modifier::REVERSED);
                        canvas.styled(line.x, y, line.width, &" ".repeat(line.width.into()), style);
                    }
                    let key = match act {
                        Act::Press(' ') => "Space".to_owned(),
                        Act::Press(key) => key.to_string(),
                        Act::Call(_) => String::new(),
                    };
                    canvas.styled(line.x + 1, y, 6, &key, style.add_modifier(Modifier::BOLD));
                    let x = if self.has_keys() { 8 } else { 1 };
                    canvas.styled(line.x + x, y, line.width.saturating_sub(x), label, style);
                }
            }
        }
    }

    fn has_keys(&self) -> bool {
        self.items.iter().any(|item| matches!(item, Item::Entry { act: Act::Press(_), .. }))
    }
}
