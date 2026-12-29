//! A list with check boxes: videos of a playlist, subtitles, links.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui_core::layout::Rect;
use ratatui_core::style::Modifier;

use super::app::Click;
use super::canvas::Canvas;
use super::files::scrolled;
use crate::look::Ink;

#[derive(Debug, Clone, Default)]
pub struct Pick {
    pub name: String,
    /// At the end of the line, such as a length or a type.
    pub note: String,
    pub is_chosen: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Picks {
    rows: Vec<Pick>,
    /// Those that a filter leaves over.
    shown: Vec<usize>,
    cursor: usize,
    offset: usize,
    page: usize,
}

impl Picks {
    pub fn new(rows: Vec<Pick>) -> Self {
        let shown = (0..rows.len()).collect();
        Self { rows, shown, ..Self::default() }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn shown(&self) -> usize {
        self.shown.len()
    }

    /// Positions of what is chosen, also of what a filter hides.
    pub fn chosen(&self) -> Vec<usize> {
        self.rows.iter().enumerate().filter(|(_, row)| row.is_chosen).map(|(index, _)| index).collect()
    }

    pub fn filter(&mut self, is_wanted: impl Fn(usize) -> bool) {
        self.shown = (0..self.rows.len()).filter(|&index| is_wanted(index)).collect();
        (self.cursor, self.offset) = (0, 0);
    }

    /// Returns whether the key belongs to the list.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        let last = self.shown.len().saturating_sub(1);
        let page = self.page.max(2) - 1;
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        self.cursor = match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (self.cursor + 1).min(last),
            KeyCode::PageUp => self.cursor.saturating_sub(page),
            KeyCode::PageDown => (self.cursor + page).min(last),
            KeyCode::Char('u') if control => self.cursor.saturating_sub(page / 2),
            KeyCode::Char('d') if control => (self.cursor + page / 2).min(last),
            KeyCode::Home | KeyCode::Char('g') => 0,
            KeyCode::End | KeyCode::Char('G') => last,
            KeyCode::Char(' ') => {
                self.toggle(self.cursor);
                self.cursor
            }
            KeyCode::Char('*') => {
                self.toggle_all();
                self.cursor
            }
            _ => return false,
        };
        true
    }

    fn toggle(&mut self, line: usize) {
        if let Some(&index) = self.shown.get(line) {
            self.rows[index].is_chosen ^= true;
        }
    }

    /// Of those that are shown.
    fn toggle_all(&mut self) {
        let chooses = !self.shown.iter().all(|&index| self.rows[index].is_chosen);
        self.shown.iter().for_each(|&index| self.rows[index].is_chosen = chooses);
    }

    pub fn click(&mut self, line: usize) {
        self.cursor = line;
        self.toggle(line);
    }

    pub fn draw(&mut self, canvas: &mut Canvas<'_>, area: Rect) {
        self.page = area.height.into();
        self.offset = scrolled(self.offset, self.cursor, area.height.into(), self.shown.len());
        canvas.scrollbar(area, self.offset, self.shown.len());
        let shown = self.shown.iter().enumerate().skip(self.offset).take(area.height.into());
        for (y, (line, &index)) in (area.y..).zip(shown) {
            let row = &self.rows[index];
            let is_current = line == self.cursor;
            let place = Rect { y, height: 1, width: area.width.saturating_sub(2), ..area };
            canvas.zone(place, Click::File(line));
            if is_current {
                canvas.text(place.x, y, 1, canvas.look.pick("▌", "▌", ">"), Ink::Accent);
            }
            let ink = if row.is_chosen { Ink::Plain } else { Ink::Faint };
            let end = canvas.right(place.right(), y, &row.note, Ink::Faint);
            let x = place.x + 2;
            let used = canvas.text(x, y, 4, if row.is_chosen { "[x] " } else { "[ ] " }, ink);
            let mut style = canvas.style(ink);
            if is_current {
                style = style.add_modifier(Modifier::BOLD);
            }
            canvas.name(x + used, y, end.saturating_sub(x + used + 1), &row.name, style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(picks: &mut Picks, c: char) {
        assert!(picks.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)));
    }

    #[test]
    fn a_filter_keeps_what_was_chosen() {
        let pick = |name: &str| Pick { name: name.into(), is_chosen: true, ..Pick::default() };
        let mut picks = Picks::new(vec![pick("a"), pick("b"), pick("c")]);
        press(&mut picks, 'j');
        press(&mut picks, ' ');
        assert_eq!(picks.chosen(), [0, 2]);
        picks.filter(|index| index > 0);
        press(&mut picks, '*');
        assert_eq!(picks.chosen(), [0, 1, 2]);
        press(&mut picks, '*');
        assert_eq!(picks.chosen(), [0]);
        assert_eq!((picks.shown(), picks.len()), (2, 3));
        picks.filter(|_| false);
        press(&mut picks, ' ');
        press(&mut picks, 'G');
        assert_eq!(picks.chosen(), [0]);
    }
}
