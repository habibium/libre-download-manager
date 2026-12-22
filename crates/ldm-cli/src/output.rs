//! Text for the terminal.

use std::io::{self, Write};

use ldm_ipc::types::{DownloadInfo, DownloadState};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// File names and error messages come from servers: drops control characters, which could
/// drive the terminal, and the invisible ones that reorder text.
pub fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if c.is_control() { '\u{fffd}' } else { c })
        .collect()
}

/// Cuts or pads to exactly `width` terminal columns.
pub fn fit(text: &str, width: usize) -> String {
    let mut fitted = cut(text, width);
    let used = fitted.width();
    fitted.extend(std::iter::repeat_n(' ', width.saturating_sub(used)));
    fitted
}

pub fn cut(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let mut result = String::new();
    let mut used = 1;
    for c in text.chars() {
        used += c.width().unwrap_or(0);
        if used > width {
            break;
        }
        result.push(c);
    }
    if width > 0 {
        result.push('…');
    }
    result
}

pub fn percent(info: &DownloadInfo) -> String {
    info.fraction().map_or_else(|| "  - ".into(), |fraction| format!("{:3.0}%", (fraction * 100.0).floor()))
}

/// "Downloading · 12.4 MB of 80.1 MB · 3.2 MB/s · 2 min 10 s left"
pub fn describe(info: &DownloadInfo) -> String {
    let text = &info.text;
    clean(&if text.summary.starts_with(&text.status) {
        text.summary.clone()
    } else if text.summary.is_empty() {
        text.status.clone()
    } else {
        format!("{} · {}", text.status, text.summary)
    })
}

pub fn table(downloads: &[DownloadInfo], out: &mut impl Write) -> io::Result<()> {
    if downloads.is_empty() {
        return writeln!(out, "No downloads.");
    }
    let id_width = downloads.iter().map(|info| info.id.to_string().len()).max().unwrap_or(0).max(2);
    let names: Vec<String> = downloads.iter().map(|info| clean(&info.filename)).collect();
    let name_width = names.iter().map(|name| name.width()).max().unwrap_or(0).clamp(4, 48);
    writeln!(out, "{:>id_width$}  DONE  {}  STATUS", "ID", fit("NAME", name_width))?;
    for (info, name) in downloads.iter().zip(&names) {
        let done = if info.state == DownloadState::Cancelled { "  - ".into() } else { percent(info) };
        writeln!(out, "{:>id_width$}  {done}  {}  {}", info.id, fit(name, name_width), describe(info))?;
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use ldm_ipc::types::format::{TextInput, display_text};

    use super::*;

    pub fn info(
        id: u64,
        filename: &str,
        state: DownloadState,
        downloaded: u64,
        total: Option<u64>,
    ) -> DownloadInfo {
        let error = (state == DownloadState::Failed).then(|| "server returned 404 Not Found".to_owned());
        let text = display_text(&TextInput {
            state,
            total,
            downloaded,
            speed: 0,
            eta_seconds: None,
            error: error.as_deref(),
            uploaded: 0,
            upload_speed: 0,
        });
        DownloadInfo {
            id,
            url: "https://example.com/a".into(),
            filename: filename.into(),
            directory: "/tmp".into(),
            state,
            total,
            downloaded,
            speed: 0,
            eta_seconds: None,
            connections: 0,
            resumable: None,
            speed_limit: 0,
            error,
            created_at: 0,
            finished_at: None,
            kind: Default::default(),
            priority: Default::default(),
            sources: 0,
            uploaded: 0,
            upload_speed: 0,
            verified: false,
            text,
        }
    }

    #[test]
    fn columns_line_up_with_wide_characters() {
        let downloads = [
            info(1, "a.iso", DownloadState::Completed, 80_000_000, Some(80_000_000)),
            info(12, "日本語.zip", DownloadState::Paused, 999, Some(1000)),
            info(13, "b", DownloadState::Failed, 0, None),
            info(14, "c", DownloadState::Downloading, 5000, None),
        ];
        let mut out = Vec::new();
        table(&downloads, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "ID  DONE  NAME        STATUS\n \
             1  100%  a.iso       Completed · 80.0 MB\n\
             12   99%  日本語.zip  Paused · 999 B of 1.0 kB\n\
             13    -   b           Failed: server returned 404 Not Found\n\
             14    -   c           Downloading · 5.0 kB · 0 B/s\n"
        );
    }

    #[test]
    fn hostile_names_cannot_drive_the_terminal() {
        assert_eq!(clean("a\x1b[2Jb\n\u{202e}gpj.exe"), "a\u{fffd}[2Jb\u{fffd}gpj.exe");
    }

    #[test]
    fn text_is_cut_to_columns() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("日本語", 4), "日… ");
        assert_eq!(fit("abc", 0), "");
    }
}
