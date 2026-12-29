//! A field for text.

use std::ops::Range;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_width::UnicodeWidthChar;

use crate::output::{is_mark, width};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    pub text: String,
    /// In bytes.
    cursor: usize,
    /// Takes several lines.
    is_multiline: bool,
}

impl Input {
    pub fn new(text: &str) -> Self {
        Self { text: text.into(), cursor: text.len(), is_multiline: false }
    }

    pub fn multiline(text: &str) -> Self {
        Self { is_multiline: true, ..Self::new(text) }
    }

    /// The cursor goes in front of the ending, which seldom changes.
    pub fn file_name(name: &str) -> Self {
        let input = Self::new(name);
        let cursor = name.rfind('.').filter(|&at| at > 0).unwrap_or(name.len());
        Self { cursor, ..input }
    }

    pub fn set(&mut self, text: &str) {
        self.text = text.into();
        self.cursor = text.len();
    }

    pub fn insert(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let is_allowed = |c: &char| !c.is_control() || (*c == '\n' && self.is_multiline);
        let text: String = text.chars().filter(is_allowed).collect();
        self.text.insert_str(self.cursor, &text);
        self.cursor += text.len();
    }

    /// Returns whether the key belongs to this field.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            // Some keyboards produce letters with both of them.
            KeyCode::Char(c) if control == alt => self.insert(c.encode_utf8(&mut [0; 4])),
            KeyCode::Char('j') if control && self.is_multiline => self.insert("\n"),
            KeyCode::Enter if alt && self.is_multiline => self.insert("\n"),
            KeyCode::Left if control || alt => self.cursor = self.word_before(),
            KeyCode::Right if control || alt => self.cursor = self.word_after(),
            KeyCode::Left => self.cursor = self.before(self.cursor),
            KeyCode::Right => self.cursor = self.after(self.cursor),
            KeyCode::Home => self.cursor = self.line().start,
            KeyCode::Char('a') if control => self.cursor = self.line().start,
            KeyCode::End => self.cursor = self.line().end,
            KeyCode::Char('e') if control => self.cursor = self.line().end,
            KeyCode::Backspace if control || alt => self.delete(self.word_before()..self.cursor),
            KeyCode::Char('w') if control => self.delete(self.word_before()..self.cursor),
            KeyCode::Backspace => self.delete(self.before(self.cursor)..self.cursor),
            KeyCode::Char('h') if control => self.delete(self.before(self.cursor)..self.cursor),
            KeyCode::Delete => self.delete(self.cursor..self.after(self.cursor)),
            KeyCode::Char('u') if control => self.delete(self.line().start..self.cursor),
            KeyCode::Char('k') if control => self.delete(self.cursor..self.line().end),
            KeyCode::Up if self.is_multiline => return self.step_line(false),
            KeyCode::Down if self.is_multiline => return self.step_line(true),
            _ => return false,
        }
        true
    }

    fn delete(&mut self, range: Range<usize>) {
        self.cursor = range.start;
        self.text.replace_range(range, "");
    }

    /// A letter goes together with its marks.
    fn before(&self, position: usize) -> usize {
        self.text[..position].char_indices().rev().find(|(_, c)| !is_mark(*c)).map_or(0, |(index, _)| index)
    }

    fn after(&self, position: usize) -> usize {
        let mut rest = self.text[position..].char_indices().skip(1);
        rest.find(|(_, c)| !is_mark(*c)).map_or(self.text.len(), |(index, _)| position + index)
    }

    fn word_before(&self) -> usize {
        let before = self.text[..self.cursor].trim_end_matches(|c: char| !c.is_alphanumeric());
        before.trim_end_matches(char::is_alphanumeric).len()
    }

    fn word_after(&self) -> usize {
        let after = self.text[self.cursor..].trim_start_matches(|c: char| !c.is_alphanumeric());
        self.text.len() - after.trim_start_matches(char::is_alphanumeric).len()
    }

    fn line(&self) -> Range<usize> {
        let start = self.text[..self.cursor].rfind('\n').map_or(0, |index| index + 1);
        let end = self.text[self.cursor..].find('\n').map_or(self.text.len(), |index| self.cursor + index);
        start..end
    }

    /// Returns whether there was one, so that the next field can take over at the end.
    fn step_line(&mut self, down: bool) -> bool {
        let line = self.line();
        let column = width(&self.text[line.start..self.cursor]);
        let target = match down {
            true if line.end < self.text.len() => line.end + 1,
            false if line.start > 0 => self.text[..line.start - 1].rfind('\n').map_or(0, |index| index + 1),
            _ => return false,
        };
        self.cursor = target;
        let line = self.line();
        self.cursor = line.start + crate::output::prefix(&self.text[line], column);
        true
    }

    /// The part of a single line that fits into `columns`, and the column of the cursor in it.
    pub fn window(&self, columns: usize) -> (&str, usize) {
        let before = width(&self.text[..self.cursor]);
        if before < columns {
            return (&self.text, before);
        }
        let mut start = self.cursor;
        let mut used = 0;
        for (index, c) in self.text[..self.cursor].char_indices().rev() {
            used += c.width().unwrap_or(0);
            if used >= columns {
                break;
            }
            start = index;
        }
        (&self.text[start..], width(&self.text[start..self.cursor]))
    }

    /// Lines of at most `columns`, and where the cursor is: line and column.
    pub fn layout(&self, columns: usize) -> (Vec<&str>, (usize, usize)) {
        let columns = columns.max(2);
        let mut lines = Vec::new();
        let mut cursor = (0, 0);
        let mut start = 0;
        for line in self.text.split('\n') {
            let end = start + line.len();
            let mut from = start;
            loop {
                let to = from + crate::output::prefix(&self.text[from..end], columns);
                let is_last = to == end;
                let holds_cursor = (from..to).contains(&self.cursor) || (is_last && self.cursor == end);
                if holds_cursor {
                    cursor = (lines.len(), width(&self.text[from..self.cursor]));
                }
                lines.push(&self.text[from..to]);
                if is_last {
                    break;
                }
                from = to;
            }
            start = end + 1;
        }
        // A full line leaves no column for the cursor at its end.
        if cursor.1 >= columns {
            cursor = (cursor.0 + 1, 0);
            lines.insert(cursor.0, "");
        }
        (lines, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(input: &mut Input, code: KeyCode, modifiers: KeyModifiers) -> bool {
        input.key(KeyEvent::new(code, modifiers))
    }

    fn typed(input: &mut Input, text: &str) {
        for c in text.chars() {
            press(input, KeyCode::Char(c), KeyModifiers::NONE);
        }
    }

    #[test]
    fn typing_and_correcting() {
        let mut input = Input::default();
        typed(&mut input, "ab日本");
        press(&mut input, KeyCode::Backspace, KeyModifiers::NONE);
        press(&mut input, KeyCode::Left, KeyModifiers::NONE);
        typed(&mut input, "é");
        assert_eq!(input.text, "abé日");
        press(&mut input, KeyCode::Home, KeyModifiers::NONE);
        press(&mut input, KeyCode::Delete, KeyModifiers::NONE);
        assert_eq!((input.text.as_str(), input.cursor), ("bé日", 0));
        press(&mut input, KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert_eq!(input.text, "");
        for code in [KeyCode::Left, KeyCode::Right, KeyCode::Backspace, KeyCode::Delete] {
            press(&mut input, code, KeyModifiers::NONE);
        }
        assert!(!press(&mut input, KeyCode::Tab, KeyModifiers::NONE));
    }

    #[test]
    fn a_new_name_is_typed_before_the_ending() {
        for (name, expected) in [("a.zip", "aX.zip"), (".bashrc", ".bashrcX"), ("notes", "notesX")] {
            let mut input = Input::file_name(name);
            typed(&mut input, "X");
            assert_eq!(input.text, expected);
        }
    }

    #[test]
    fn a_letter_is_deleted_with_its_marks() {
        let mut input = Input::new("ae\u{301}\u{302}");
        press(&mut input, KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!(input.text, "a");
    }

    #[test]
    fn words_are_deleted_as_a_whole() {
        let mut input = Input::new("https://example.com/file.iso");
        press(&mut input, KeyCode::Char('w'), KeyModifiers::CONTROL);
        assert_eq!(input.text, "https://example.com/file.");
        press(&mut input, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert_eq!(input.text, "");
    }

    #[test]
    fn a_single_line_stays_one() {
        let mut input = Input::new("a");
        input.insert("b\r\nc\x1b[31m\t");
        assert_eq!(input.text, "abc[31m");
        let mut input = Input::multiline("a");
        input.insert("b\r\nc\rd");
        assert_eq!(input.text, "ab\nc\nd");
        assert!(press(&mut input, KeyCode::Up, KeyModifiers::NONE));
        assert!(press(&mut input, KeyCode::Up, KeyModifiers::NONE));
        assert!(!press(&mut input, KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(input.cursor, 1);
    }

    #[test]
    fn the_cursor_stays_visible() {
        let mut input = Input::new("0123456789");
        assert_eq!(input.window(5), ("6789", 4));
        press(&mut input, KeyCode::Home, KeyModifiers::NONE);
        assert_eq!(input.window(5), ("0123456789", 0));

        let input = Input::multiline("0123456789\nab");
        assert_eq!(input.layout(4), (vec!["0123", "4567", "89", "ab"], (3, 2)));
        let input = Input::multiline("0123");
        assert_eq!(input.layout(4), (vec!["0123", ""], (1, 0)));
        assert_eq!(Input::multiline("").layout(4), (vec![""], (0, 0)));
    }
}
