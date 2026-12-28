//! The settings as a page, with the words and groups of every app.

use crossterm::event::{KeyCode, KeyEvent};
use ldm_ipc::types::{MediaTools, Settings, ToolOrigin};
use ratatui_core::layout::Rect;
use ratatui_core::style::Modifier;

use super::app::Click;
use super::canvas::Canvas;
use super::files::scrolled;
use crate::look::Ink;
use crate::output::{clean, wrap};
use crate::settings::{GROUPS, Key, Takes};
use crate::video::{need, whole_percent};

const LABEL: u16 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Gap,
    Heading(&'static str),
    Setting(Key),
    /// Those for videos.
    Programs,
}

#[derive(Debug, Default)]
pub struct Options {
    cursor: usize,
    offset: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    None,
    /// To the next value, or the one before.
    Turn(Key, bool),
    Type(Key),
    Programs,
}

pub fn rows() -> Vec<Row> {
    let mut rows = Vec::new();
    for (title, keys) in GROUPS {
        if !rows.is_empty() {
            rows.push(Row::Gap);
        }
        rows.push(Row::Heading(title));
        rows.extend(keys.iter().map(|key| Row::Setting(*key)));
        if keys.contains(&Key::VideoFormat) {
            rows.push(Row::Programs);
        }
    }
    rows
}

fn is_choosable(row: &Row) -> bool {
    matches!(row, Row::Setting(_) | Row::Programs)
}

/// The next value of a switch or choice, as [`Key::patch`] takes it.
pub fn turned(key: Key, settings: &Settings, forward: bool) -> Option<String> {
    let value = key.text(settings);
    match key.takes() {
        Takes::Switch => Some(if value == "on" { "off" } else { "on" }.into()),
        Takes::Choice(words) => {
            let at = words.iter().position(|word| *word == value).unwrap_or(0);
            let next = if forward { at + 1 } else { at + words.len() - 1 };
            Some(words[next % words.len()].into())
        }
        Takes::Text => None,
    }
}

impl Options {
    /// `None` if the key does something else.
    pub fn key(&mut self, key: KeyEvent, page: usize) -> Option<Change> {
        let rows = rows();
        let last = rows.len() - 1;
        self.settle(&rows, true);
        let (target, down) = match key.code {
            KeyCode::Up | KeyCode::Char('k') => (self.cursor.saturating_sub(1), false),
            KeyCode::Down | KeyCode::Char('j') => ((self.cursor + 1).min(last), true),
            KeyCode::PageUp => (self.cursor.saturating_sub(page.max(2) - 1), false),
            KeyCode::PageDown => ((self.cursor + page.max(2) - 1).min(last), true),
            KeyCode::Home | KeyCode::Char('g') => (0, true),
            KeyCode::End | KeyCode::Char('G') => (last, false),
            KeyCode::Enter | KeyCode::Char(' ') => return Some(self.change(true)),
            KeyCode::Right => return Some(self.turn(true)),
            KeyCode::Left => return Some(self.turn(false)),
            _ => return None,
        };
        self.cursor = target;
        self.settle(&rows, down);
        Some(Change::None)
    }

    fn settle(&mut self, rows: &[Row], down: bool) {
        let is_fine = |index: &usize| rows.get(*index).is_some_and(is_choosable);
        let next = match down {
            true => (self.cursor..rows.len()).find(is_fine),
            false => (0..=self.cursor).rev().find(is_fine),
        };
        let first = || (0..rows.len()).find(is_fine);
        self.cursor = next.or_else(first).unwrap_or(0);
    }

    fn current(&self) -> Row {
        let rows = rows();
        rows.get(self.cursor).copied().filter(is_choosable).unwrap_or(Row::Setting(Key::DownloadDir))
    }

    fn change(&self, forward: bool) -> Change {
        match self.current() {
            Row::Setting(key) if matches!(key.takes(), Takes::Text) => Change::Type(key),
            Row::Setting(key) => Change::Turn(key, forward),
            _ => Change::Programs,
        }
    }

    fn turn(&self, forward: bool) -> Change {
        match self.change(forward) {
            Change::Turn(key, forward) => Change::Turn(key, forward),
            _ => Change::None,
        }
    }

    pub fn click(&mut self, row: usize) -> Change {
        self.cursor = row;
        self.change(true)
    }

    /// Returns how many rows there was room for.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        settings: &Settings,
        tools: Option<&MediaTools>,
    ) -> usize {
        let rows = rows();
        self.settle(&rows, true);
        let help = match self.current() {
            Row::Setting(key) => key.help().to_owned(),
            _ => tools.map(programs_help).unwrap_or_default(),
        };
        let help = wrap(&help, area.width.saturating_sub(2).into());
        // The space for it stays the same, so that nothing jumps.
        let below = if area.height >= 14 { 3 } else { 1 };
        let list = Rect { height: area.height.saturating_sub(below + 1), ..area };
        for (y, line) in (list.bottom() + 1..area.bottom()).zip(&help) {
            canvas.text(area.x, y, area.width, line, Ink::Faint);
        }
        // The heading above the first setting comes along.
        let first = if self.cursor <= 1 { 0 } else { self.cursor };
        self.offset = scrolled(self.offset, first, list.height.into(), rows.len());
        canvas.scrollbar(list, self.offset, rows.len());
        for (y, (index, row)) in (list.y..list.bottom()).zip(rows.iter().enumerate().skip(self.offset)) {
            let line = Rect { y, height: 1, width: list.width.saturating_sub(2), ..list };
            let (label, value) = match row {
                Row::Gap => continue,
                Row::Heading(title) => {
                    canvas.text(line.x, y, line.width, title, Ink::Strong);
                    continue;
                }
                Row::Setting(key) => (key.label(), value_text(*key, settings)),
                Row::Programs => ("Programs for videos", tools.map(programs_value).unwrap_or_default()),
            };
            canvas.zone(line, Click::Option(index));
            let is_current = index == self.cursor;
            if is_current {
                canvas.text(line.x, y, 1, canvas.look.pick("▌", "▌", ">"), Ink::Accent);
            }
            let mut style = canvas.style(if is_current { Ink::Strong } else { Ink::Plain });
            let label_width = LABEL.min(line.width / 2);
            canvas.styled(line.x + 2, y, label_width.saturating_sub(3), label, style);
            if is_current {
                style = style.add_modifier(Modifier::REVERSED);
            }
            let x = line.x + label_width;
            canvas.styled(x, y, line.right().saturating_sub(x), &value, style);
        }
        list.height.into()
    }
}

fn value_text(key: Key, settings: &Settings) -> String {
    let value = key.text(settings);
    match (key.takes(), value.as_str()) {
        (Takes::Switch, "on") => "[x]".into(),
        (Takes::Switch, _) => "[ ]".into(),
        (Takes::Choice(_), lines) if key == Key::VideoQuality && lines != "best" => format!("{lines}p"),
        _ => value,
    }
}

fn programs_value(tools: &MediaTools) -> String {
    let there: Vec<String> = tools
        .tools
        .iter()
        .filter(|tool| tool.origin != ToolOrigin::Missing)
        .map(|tool| format!("{} {}", clean(&tool.name), clean(tool.version.as_deref().unwrap_or_default())))
        .map(|text| text.trim().to_owned())
        .collect();
    match (tools.is_supported, tools.progress) {
        (false, _) => "cannot run here".into(),
        (_, Some(progress)) => format!("getting them, {}", whole_percent(progress)),
        (_, None) if !tools.is_ready => "missing".into(),
        _ => there.join(", "),
    }
}

fn programs_help(tools: &MediaTools) -> String {
    match tools.is_ready || !tools.is_supported {
        true => "They find and fetch videos. Enter shows more and updates them".into(),
        false => format!("{}. Enter gets them", need(tools)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_go_round() {
        let mut settings = Settings::default();
        assert_eq!(turned(Key::Mirrors, &settings, true).as_deref(), Some("off"));
        assert_eq!(turned(Key::VideoQuality, &settings, true).as_deref(), Some("2160"));
        assert_eq!(turned(Key::VideoQuality, &settings, false).as_deref(), Some("360"));
        // Another program may have set one that is not among the usual ones.
        settings.media.max_height = Some(999);
        assert_eq!(turned(Key::VideoQuality, &settings, true).as_deref(), Some("2160"));
        assert_eq!(turned(Key::SpeedLimit, &settings, true), None);
    }

    #[test]
    fn every_setting_has_a_row() {
        let rows = rows();
        assert!(Key::all().all(|key| rows.contains(&Row::Setting(key))));
        assert!(rows.contains(&Row::Programs));
    }
}
