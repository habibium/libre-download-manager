//! Draws into the buffer of `ratatui`, column by column.

use std::borrow::Cow;
use std::num::NonZeroU16;

use ratatui_core::buffer::{Buffer, CellDiffOption};
use ratatui_core::layout::{Position, Rect};
use ratatui_core::style::{Color, Modifier, Style};
use unicode_width::UnicodeWidthChar;

use super::app::Click;
use crate::look::{Ink, Line, Look};
use crate::output::{clean, cut_middle, cut_with, is_mark, widest, width};

/// Invisible. Ends a run of text that is written from right to left, so that the numbers after it
/// stay in their columns.
const LEFT_TO_RIGHT: char = '\u{200e}';

/// Below a run. Never sent, but differs from an empty cell, so that whatever comes next there is.
const COVERED: &str = "\u{a0}";

pub struct Canvas<'a> {
    pub buffer: &'a mut Buffer,
    pub look: Look,
    /// What a click means, the topmost last.
    pub zones: Vec<(Rect, Click)>,
    pub cursor: Option<Position>,
    /// Text that has to be written in one go, with its place.
    runs: Vec<(Rect, String)>,
}

pub fn style(ink: Ink, look: Look) -> Style {
    let (color, modifier) = match ink {
        Ink::Plain => (Color::Reset, Modifier::empty()),
        Ink::Strong => (Color::Reset, Modifier::BOLD),
        Ink::Faint => (Color::Reset, Modifier::DIM),
        Ink::Accent => (Color::Cyan, Modifier::empty()),
        Ink::Second => (Color::Magenta, Modifier::empty()),
        Ink::Good => (Color::Green, Modifier::empty()),
        Ink::Warn => (Color::Yellow, Modifier::empty()),
        Ink::Bad => (Color::Red, Modifier::empty()),
    };
    let color = if look.color { color } else { Color::Reset };
    Style::new().fg(color).add_modifier(modifier)
}

fn is_plain(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b' '..=b'~'))
}

fn cut_widest(text: &str, columns: usize, ellipsis: &str) -> String {
    let mut shown = text.to_owned();
    while widest(&shown) > columns {
        shown.truncate(shown.trim_end_matches(ellipsis).len());
        match shown.pop() {
            Some(_) if columns > widest(ellipsis) => shown.push_str(ellipsis),
            Some(_) => {}
            None => break,
        }
    }
    shown
}

fn is_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefe}'
        | '\u{10800}'..='\u{10fff}' | '\u{1e800}'..='\u{1efff}')
}

impl<'a> Canvas<'a> {
    pub fn new(buffer: &'a mut Buffer, look: Look) -> Self {
        Self { buffer, look, zones: Vec::new(), cursor: None, runs: Vec::new() }
    }

    pub fn style(&self, ink: Ink) -> Style {
        style(ink, self.look)
    }

    /// What will appear for this text. Nothing else reaches the buffer.
    fn legible<'t>(&self, text: &'t str) -> Cow<'t, str> {
        if is_plain(text) {
            return Cow::Borrowed(text);
        }
        let text = clean(text);
        Cow::Owned(self.look.text(&text).into_owned())
    }

    pub fn width(&self, text: &str) -> u16 {
        width(&self.legible(text)) as u16
    }

    /// Returns the columns used.
    pub fn text(&mut self, x: u16, y: u16, room: u16, text: &str, ink: Ink) -> u16 {
        self.styled(x, y, room, text, self.style(ink))
    }

    pub fn styled(&mut self, x: u16, y: u16, room: u16, text: &str, style: Style) -> u16 {
        let room = room.min(self.buffer.area.right().saturating_sub(x));
        if room == 0 || y >= self.buffer.area.bottom() {
            return 0;
        }
        let text = self.legible(text);
        if text.chars().any(is_mark) {
            return self.run(x, y, room, &text, style);
        }
        let text = cut_with(&text, room.into(), self.look.ellipsis());
        let mut end = x;
        for c in text.chars() {
            let columns = c.width().unwrap_or(0) as u16;
            self.make_room(end, y, columns);
            let cell = &mut self.buffer[(end, y)];
            // Nothing of what was drawn below, such as a line behind a title.
            cell.reset();
            cell.set_char(c);
            cell.set_style(style);
            for follower in end + 1..end + columns {
                let cell = &mut self.buffer[(follower, y)];
                cell.reset();
                cell.set_style(style);
            }
            end += columns;
        }
        if end > x && text.chars().any(is_right_to_left) {
            self.append(end - 1, y, LEFT_TO_RIGHT);
        }
        end - x
    }

    /// A single cell holds all of it, padded to what the most generous terminal needs. So nothing
    /// that follows can cover its end, and it cannot cover what follows.
    fn run(&mut self, x: u16, y: u16, room: u16, text: &str, style: Style) -> u16 {
        let mut text = cut_widest(text, room.into(), self.look.ellipsis());
        let columns = widest(&text) as u16;
        for column in x..x + columns {
            self.make_room(column, y, 1);
            let cell = &mut self.buffer[(column, y)];
            cell.reset();
            cell.set_style(style);
        }
        if text.chars().any(is_right_to_left) {
            text.push(LEFT_TO_RIGHT);
        }
        self.set_run(x, y, &text, columns);
        self.runs.push((Rect::new(x, y, columns, 1), text));
        columns
    }

    fn set_run(&mut self, x: u16, y: u16, text: &str, columns: u16) {
        for column in x + 1..x + columns {
            self.buffer[(column, y)].set_symbol(COVERED);
        }
        let padding = " ".repeat(usize::from(columns).saturating_sub(width(text)));
        let cell = &mut self.buffer[(x, y)];
        cell.set_symbol(&format!("{text}{padding}"));
        cell.set_diff_option(CellDiffOption::ForcedWidth(
            NonZeroU16::new(columns).unwrap_or(NonZeroU16::MIN),
        ));
    }

    /// The name of a file, which keeps its end if it is too long.
    pub fn name(&mut self, x: u16, y: u16, room: u16, name: &str, style: Style) -> u16 {
        let name = self.legible(name);
        let ellipsis = self.look.ellipsis();
        let mut columns = usize::from(room);
        let mut shown = cut_middle(&name, columns, ellipsis);
        while widest(&shown) > room.into() && columns > 0 {
            columns -= 1;
            shown = cut_middle(&name, columns, ellipsis);
        }
        self.styled(x, y, room, &shown, style)
    }

    fn append(&mut self, mut x: u16, y: u16, c: char) {
        // The second half of a wide character.
        if x > 0 && width(self.buffer[(x - 1, y)].symbol()) > 1 {
            x -= 1;
        }
        let cell = &mut self.buffer[(x, y)];
        let symbol = format!("{}{c}", cell.symbol());
        cell.set_symbol(&symbol);
    }

    /// Half of a wide character must not stay behind.
    fn make_room(&mut self, x: u16, y: u16, columns: u16) {
        let covers = |(area, _): &(Rect, String)| area.y == y && area.x < x + columns && x < area.right();
        if let Some(index) = self.runs.iter().position(covers) {
            let (area, text) = self.runs.swap_remove(index);
            let left = cut_widest(&text, x.saturating_sub(area.x).into(), "");
            for column in area.left()..area.right() {
                self.buffer[(column, y)].set_symbol(" ").set_diff_option(CellDiffOption::None);
            }
            if !left.is_empty() {
                let columns = widest(&left) as u16;
                self.set_run(area.x, y, &left, columns);
                self.runs.push((Rect { width: columns, ..area }, left));
            }
        }
        if x > 0 && width(self.buffer[(x - 1, y)].symbol()) > 1 {
            self.buffer[(x - 1, y)].set_symbol(" ");
        }
        let last = x + columns - 1;
        if width(self.buffer[(last, y)].symbol()) > 1 && last + 1 < self.buffer.area.right() {
            self.buffer[(last + 1, y)].set_symbol(" ");
        }
    }

    /// Ends right before column `right`. Returns where it starts.
    pub fn right(&mut self, right: u16, y: u16, text: &str, ink: Ink) -> u16 {
        let x = right.saturating_sub(self.width(text));
        self.text(x, y, right - x, text, ink);
        x
    }

    pub fn line(&mut self, x: u16, y: u16, room: u16, line: &Line) -> u16 {
        let mut used = 0;
        for span in line {
            used += self.text(x + used, y, room - used, &span.text, span.ink);
        }
        used
    }

    pub fn clear(&mut self, area: Rect) {
        for y in area.top()..area.bottom() {
            for x in [area.left(), area.right() - 1] {
                self.make_room(x, y, 1);
            }
            for x in area.left()..area.right() {
                self.buffer[(x, y)].reset();
            }
        }
    }

    pub fn restyle(&mut self, area: Rect, style: Style) {
        self.buffer.set_style(area, style);
    }

    pub fn horizontal(&mut self, x: u16, y: u16, length: u16, ink: Ink) {
        let line = self.look.pick("─", "─", "-").repeat(length.into());
        self.text(x, y, length, &line, ink);
    }

    /// An empty box with a title. Returns the area inside.
    pub fn frame(&mut self, area: Rect, title: &str) -> Rect {
        self.clear(area);
        let look = self.look;
        let (right, bottom) = (area.right() - 1, area.bottom() - 1);
        self.horizontal(area.x, area.y, area.width, Ink::Faint);
        self.horizontal(area.x, bottom, area.width, Ink::Faint);
        for y in area.y + 1..bottom {
            for x in [area.x, right] {
                self.text(x, y, 1, look.pick("│", "│", "|"), Ink::Faint);
            }
        }
        for (x, y, corner) in [
            (area.x, area.y, look.pick("╭", "┌", "+")),
            (right, area.y, look.pick("╮", "┐", "+")),
            (area.x, bottom, look.pick("╰", "└", "+")),
            (right, bottom, look.pick("╯", "┘", "+")),
        ] {
            self.text(x, y, 1, corner, Ink::Faint);
        }
        let room = area.width.saturating_sub(4);
        self.text(area.x + 2, area.y, room, &format!(" {title} "), Ink::Strong);
        Rect { x: area.x + 2, y: area.y + 1, width: room, height: area.height.saturating_sub(2) }
    }

    /// In the last column of `area`, if not everything fits.
    pub fn scrollbar(&mut self, area: Rect, offset: usize, total: usize) {
        let height = usize::from(area.height);
        if total <= height || height < 2 {
            return;
        }
        let length = (height * height / total).max(1);
        let start = (offset * (height - length)).div_ceil(total - height).min(height - length);
        for row in 0..height {
            let is_thumb = (start..start + length).contains(&row);
            let (glyph, ink) = match is_thumb {
                true => (self.look.pick("┃", "█", "#"), Ink::Plain),
                false => (self.look.pick("│", "│", "|"), Ink::Faint),
            };
            self.text(area.right() - 1, area.y + row as u16, 1, glyph, ink);
        }
    }

    pub fn zone(&mut self, area: Rect, click: Click) {
        self.zones.push((area, click));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::tests::{ASCII, UNICODE};

    fn draw(look: Look, body: impl FnOnce(&mut Canvas<'_>)) -> Vec<String> {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 12, 1));
        body(&mut Canvas::new(&mut buffer, look));
        buffer.content.iter().map(|cell| cell.symbol().to_owned()).collect()
    }

    #[test]
    fn nothing_hostile_reaches_a_cell() {
        let cells = draw(UNICODE, |canvas| {
            canvas.text(0, 0, 12, "a\x1b[31m\x07b", Ink::Plain);
        });
        assert_eq!(cells.concat().trim_end(), "a\u{fffd}[31m\u{fffd}b");
        assert!(cells.iter().all(|cell| !cell.contains(char::is_control)));
    }

    #[test]
    fn wide_characters_take_two_cells() {
        let cells = draw(UNICODE, |canvas| {
            assert_eq!(canvas.text(0, 0, 12, "日x", Ink::Plain), 3);
        });
        assert_eq!(cells[..3], ["日", " ", "x"]);
    }

    #[test]
    fn text_with_marks_is_one_run() {
        let cells = draw(UNICODE, |canvas| {
            assert_eq!(canvas.text(0, 0, 12, "বাংলা.zip", Ink::Plain), 9);
        });
        assert_eq!(cells[0], "বাংলা.zip  ");
        assert!(cells[1..9].iter().all(|cell| cell == COVERED));
        assert_eq!(cells[9..].concat(), "   ");

        let cells = draw(UNICODE, |canvas| {
            canvas.text(0, 0, 12, "বাংলা.zip", Ink::Plain);
            canvas.text(4, 0, 2, "ab", Ink::Plain);
        });
        assert_eq!(cells[0], "বাংল ");
        assert_eq!(cells[4..].concat(), "ab      ");
    }

    #[test]
    fn long_runs_are_cut_to_their_room() {
        for room in 0..12 {
            let mut used = 0;
            let cells = draw(UNICODE, |canvas| {
                let style = Style::new();
                used = canvas.name(0, 0, room, "বাংলা বাংলা বাংলা.zip", style);
            });
            assert!(used <= room, "{used} of {room}");
            assert!(widest(cells[0].trim_end()) <= room.max(1).into(), "{cells:?}");
        }
    }

    #[test]
    fn numbers_after_hebrew_stay_in_their_column() {
        let cells = draw(UNICODE, |canvas| {
            canvas.text(0, 0, 6, "שלום", Ink::Plain);
            canvas.text(8, 0, 4, "62%", Ink::Plain);
        });
        assert_eq!(cells[3], "ם\u{200e}");
        assert_eq!(cells[8], "6");
    }

    #[test]
    fn no_half_of_a_wide_character_stays() {
        let cells = draw(UNICODE, |canvas| {
            canvas.text(0, 0, 12, "日本語", Ink::Plain);
            canvas.text(1, 0, 2, "ab", Ink::Plain);
        });
        assert_eq!(cells[..6], [" ", "a", "b", " ", "語", " "]);
    }

    #[test]
    fn plain_terminals_get_plain_characters() {
        let cells = draw(ASCII, |canvas| {
            canvas.text(0, 0, 12, "日本… é", Ink::Plain);
        });
        assert_eq!(cells.concat().trim_end(), "??... ?");
    }
}
