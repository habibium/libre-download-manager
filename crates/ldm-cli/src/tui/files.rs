//! The files of a torrent with check boxes, before and after it is added.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ldm_ipc::types::{TorrentFile, format};
use ratatui_core::layout::Rect;
use ratatui_core::style::Modifier;

use super::app::Click;
use super::canvas::Canvas;
use crate::look::Ink;
use crate::torrent::{Row, tree};

#[derive(Debug, Clone, Default)]
pub struct FileList {
    pub cursor: usize,
    offset: usize,
    /// How many were visible the last time.
    page: usize,
}

impl FileList {
    /// Returns whether the key moved the cursor.
    pub fn key(&mut self, key: KeyEvent, count: usize) -> bool {
        let last = count.saturating_sub(1);
        let page = self.page.max(2) - 1;
        self.cursor = match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => (self.cursor + 1).min(last),
            KeyCode::PageUp => self.cursor.saturating_sub(page),
            KeyCode::PageDown => (self.cursor + page).min(last),
            KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => {
                self.cursor.saturating_sub(page / 2)
            }
            KeyCode::Char('d') if key.modifiers == KeyModifiers::CONTROL => {
                (self.cursor + page / 2).min(last)
            }
            KeyCode::Home | KeyCode::Char('g') => 0,
            KeyCode::End | KeyCode::Char('G') => last,
            _ => return false,
        };
        true
    }

    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        files: &[TorrentFile],
        is_new: bool,
        focused: bool,
    ) {
        let rows = tree(files);
        self.page = area.height.into();
        self.cursor = self.cursor.min(rows.len().saturating_sub(1));
        self.offset = scrolled(self.offset, self.cursor, area.height.into(), rows.len());
        canvas.scrollbar(area, self.offset, rows.len());
        let shown = rows.iter().enumerate().skip(self.offset).take(area.height.into());
        for (y, (index, row)) in (area.y..).zip(shown) {
            let line = Rect { y, height: 1, width: area.width.saturating_sub(2), ..area };
            canvas.zone(line, Click::File(index));
            self.draw_row(canvas, line, row, files, is_new, focused && index == self.cursor);
        }
    }

    fn draw_row(
        &self,
        canvas: &mut Canvas<'_>,
        line: Rect,
        row: &Row,
        files: &[TorrentFile],
        is_new: bool,
        current: bool,
    ) {
        let of_row = || row.files.iter().map(|&index| &files[index]);
        let chosen = of_row().filter(|file| file.selected).count();
        let mark = match chosen {
            0 => "[ ] ",
            chosen if chosen == row.files.len() => "[x] ",
            _ => "[-] ",
        };
        let ink = if chosen == 0 { Ink::Faint } else { Ink::Plain };
        if current {
            canvas.text(line.x, line.y, 1, canvas.look.pick("▌", "▌", ">"), Ink::Accent);
        }
        let size: u64 = of_row().map(|file| file.size).sum();
        let mut figures = format!("{:>9}", format::size(size));
        if !is_new {
            // Of a folder, what is wanted counts.
            let counts = || of_row().filter(|file| file.selected || chosen == 0);
            let downloaded: u64 = counts().map(|file| file.downloaded).sum();
            let percent = (downloaded * 100).checked_div(counts().map(|file| file.size).sum()).unwrap_or(100);
            figures.push_str(&if chosen == 0 && downloaded == 0 {
                "     -".into()
            } else {
                format!("  {percent:3}%")
            });
        }
        let start = canvas.right(line.right(), line.y, &figures, ink);
        let indent = (row.depth.min(8) * 2) as u16;
        let x = line.x + 2 + indent;
        let room = start.saturating_sub(x + 1);
        let used = canvas.text(x, line.y, room, mark, ink);
        let name = format!("{}{}", row.name, if row.is_folder { "/" } else { "" });
        let mut style = canvas.style(ink);
        if current {
            style = style.add_modifier(Modifier::BOLD);
        }
        canvas.name(x + used, line.y, room.saturating_sub(used), &name, style);
    }

    /// Turns the file or folder at the cursor on, or off if all of it is on.
    pub fn toggle(&self, files: &mut [TorrentFile]) {
        if let Some(row) = tree(files).into_iter().nth(self.cursor) {
            let select = !row.files.iter().all(|&index| files[index].selected);
            row.files.iter().for_each(|&index| files[index].selected = select);
        }
    }
}

pub fn toggle_all(files: &mut [TorrentFile]) {
    let select = !files.iter().all(|file| file.selected);
    files.iter_mut().for_each(|file| file.selected = select);
}

pub fn chosen(files: &[TorrentFile]) -> Vec<u32> {
    files.iter().filter(|file| file.selected).map(|file| file.index).collect()
}

/// The first line to show, so that `cursor` is among the visible ones.
pub fn scrolled(offset: usize, cursor: usize, height: usize, total: usize) -> usize {
    let lowest = (cursor + 1).saturating_sub(height);
    offset.clamp(lowest, cursor.max(lowest)).min(total.saturating_sub(height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::torrent::tests::file;

    #[test]
    fn folders_switch_everything_in_them() {
        let mut files = [file(0, "a/1", 5), file(1, "a/2", 5), file(2, "b", 5)];
        files[0].selected = false;
        let list = FileList::default();
        list.toggle(&mut files);
        assert_eq!(chosen(&files), [0, 1, 2]);
        list.toggle(&mut files);
        assert_eq!(chosen(&files), [2]);
        toggle_all(&mut files);
        assert_eq!(chosen(&files), [0, 1, 2]);
        toggle_all(&mut files);
        assert!(chosen(&files).is_empty());
    }

    #[test]
    fn the_cursor_is_always_visible() {
        assert_eq!(scrolled(0, 0, 5, 20), 0);
        assert_eq!(scrolled(0, 7, 5, 20), 3);
        assert_eq!(scrolled(10, 7, 5, 20), 7);
        assert_eq!(scrolled(6, 7, 5, 20), 6);
        assert_eq!(scrolled(18, 19, 5, 20), 15);
        assert_eq!(scrolled(3, 1, 5, 2), 0);
    }
}
