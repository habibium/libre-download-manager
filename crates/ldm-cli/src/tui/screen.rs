//! Sends what has changed to the terminal.

use std::io::{self, Write};

use ratatui_core::backend::{Backend, ClearType, WindowSize};
use ratatui_core::buffer::Cell;
use ratatui_core::layout::{Position, Size};
use ratatui_core::style::{Color, Modifier};

use crate::output::width;
use crate::platform;

const FALLBACK: Size = Size::new(80, 24);
/// Terminals that know this show everything in between at once.
const BEGIN: &[u8] = b"\x1b[?2026h";
const END: &[u8] = b"\x1b[?2026l";

/// Unlike the backends of `ratatui`, it does not rely on the terminal agreeing about the width of
/// foreign characters.
pub struct Screen<W: Write> {
    out: W,
    frame: Vec<u8>,
    cursor_shown: Option<bool>,
    cursor: Option<Position>,
}

impl<W: Write> Screen<W> {
    pub fn new(out: W) -> Self {
        Self { out, frame: Vec::new(), cursor_shown: None, cursor: None }
    }

    /// After another program has used the terminal.
    pub fn forget(&mut self) {
        (self.cursor_shown, self.cursor) = (None, None);
    }

    /// Outside of a frame, such as for the clipboard.
    pub fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)?;
        self.out.flush()
    }

    fn move_to(&mut self, x: u16, y: u16) {
        self.frame.extend_from_slice(format!("\x1b[{};{}H", y + 1, x + 1).as_bytes());
    }

    fn show(&mut self, shown: bool) {
        if self.cursor_shown.replace(shown) != Some(shown) {
            self.frame.extend_from_slice(if shown { b"\x1b[?25h" } else { b"\x1b[?25l" });
        }
    }
}

/// Every terminal draws these one column wide.
fn is_reliable(symbol: &str) -> bool {
    let mut chars = symbol.chars();
    let first = chars.next().unwrap_or(' ');
    chars.next().is_none()
        && matches!(first, ' '..='~' | '\u{2500}'..='\u{25ff}' | '↑' | '↓' | '·' | '…' | '✓' | '✗')
}

fn style(cell: &Cell) -> String {
    let mut code = String::from("\x1b[0");
    for (modifier, number) in
        [(Modifier::BOLD, "1"), (Modifier::DIM, "2"), (Modifier::UNDERLINED, "4"), (Modifier::REVERSED, "7")]
    {
        if cell.modifier.contains(modifier) {
            code.push(';');
            code.push_str(number);
        }
    }
    let color = match cell.fg {
        Color::Red => ";31",
        Color::Green => ";32",
        Color::Yellow => ";33",
        Color::Blue => ";34",
        Color::Magenta => ";35",
        Color::Cyan => ";36",
        _ => "",
    };
    code.push_str(color);
    code.push('m');
    code
}

impl<W: Write> Backend for Screen<W> {
    type Error = io::Error;

    fn draw<'a, I: Iterator<Item = (u16, u16, &'a Cell)>>(&mut self, content: I) -> io::Result<()> {
        let mut at = None;
        let mut current = String::from("\x1b[0m");
        let mut is_first = true;
        for (x, y, cell) in content {
            if is_first {
                self.frame.extend_from_slice(b"\x1b[0m");
                is_first = false;
            }
            let style = style(cell);
            if style != current {
                self.frame.extend_from_slice(style.as_bytes());
                current = style;
            }
            if at != Some((x, y)) {
                self.move_to(x, y);
            }
            let symbol = cell.symbol();
            if is_reliable(symbol) {
                self.frame.extend_from_slice(symbol.as_bytes());
                at = Some((x + 1, y));
            } else {
                // First erases all of its columns, then does not trust where the cursor is.
                self.frame.extend(std::iter::repeat_n(b' ', width(symbol)));
                self.move_to(x, y);
                self.frame.extend_from_slice(symbol.trim_end().as_bytes());
                at = None;
            }
        }
        if !is_first {
            self.frame.extend_from_slice(b"\x1b[0m");
            self.cursor = None;
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.show(false);
        Ok(())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.show(true);
        Ok(())
    }

    /// Never asks the terminal: the answer would mix with what is typed.
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(self.cursor.unwrap_or(Position::ORIGIN))
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let position = position.into();
        if self.cursor.replace(position) != Some(position) {
            self.move_to(position.x, position.y);
        }
        Ok(())
    }

    fn clear(&mut self) -> io::Result<()> {
        self.cursor = None;
        self.frame.extend_from_slice(b"\x1b[0m\x1b[H\x1b[2J");
        Ok(())
    }

    fn clear_region(&mut self, _: ClearType) -> io::Result<()> {
        self.clear()
    }

    fn size(&self) -> io::Result<Size> {
        let size = platform::terminal_size().filter(|&(columns, rows)| columns > 0 && rows > 0);
        let clamp = |length: usize| u16::try_from(length).unwrap_or(u16::MAX);
        // More cells than any screen has would only cost memory.
        Ok(size.map_or(FALLBACK, |(columns, rows)| Size::new(clamp(columns.min(1000)), clamp(rows.min(500)))))
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        Ok(WindowSize { columns_rows: self.size()?, pixels: Size::ZERO })
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.frame.is_empty() {
            return Ok(());
        }
        let frame = std::mem::take(&mut self.frame);
        self.out.write_all(&[BEGIN, &frame, END].concat())?;
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use ratatui_core::buffer::Buffer;
    use ratatui_core::layout::Rect;
    use ratatui_core::style::Style;

    use super::*;

    fn sent(buffer: &Buffer) -> String {
        let mut screen = Screen::new(Vec::new());
        let empty = Buffer::empty(buffer.area);
        screen.draw(empty.diff(buffer).into_iter()).unwrap();
        screen.flush().unwrap();
        String::from_utf8(screen.out).unwrap()
    }

    #[test]
    fn nothing_new_sends_nothing() {
        assert_eq!(sent(&Buffer::empty(Rect::new(0, 0, 9, 2))), "");
        let mut screen = Screen::new(Vec::new());
        for _ in 0..3 {
            screen.hide_cursor().unwrap();
            screen.flush().unwrap();
        }
        assert_eq!(screen.out, b"\x1b[?2026h\x1b[?25l\x1b[?2026l");
    }

    #[test]
    fn foreign_characters_cannot_shift_the_rest() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 9, 1));
        buffer.set_string(0, 0, "a日b", Style::new());
        assert_eq!(sent(&buffer), "\x1b[?2026h\x1b[0m\x1b[1;1Ha  \x1b[1;2H日\x1b[1;4Hb\x1b[0m\x1b[?2026l");
    }

    #[test]
    fn styles_use_the_colours_of_the_terminal() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 9, 1));
        buffer.set_string(0, 0, "ab", Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD));
        assert!(sent(&buffer).contains("\x1b[0;1;36m\x1b[1;1Hab\x1b[0m"));
    }
}
