//! Text for the terminal.

use std::io::{self, Write};

use ldm_ipc::types::{DownloadInfo, DownloadState, Priority};
use unicode_width::UnicodeWidthChar;

use crate::secret::mask;

/// More marks on one letter than any language needs.
const MAX_MARKS: usize = 4;

/// File names and error messages come from servers: drops control characters, which could
/// drive the terminal, the invisible ones that reorder or hide text, and the joiners of
/// emoji, whose width differs between terminals.
pub fn clean(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut marks = 0;
    for c in text.chars() {
        let previous = result.chars().next_back();
        match c {
            '\u{2028}' | '\u{2029}' => result.push('\u{fffd}'),
            c if c.is_control() => result.push('\u{fffd}'),
            '\u{fe00}'..='\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}' => {}
            c if is_invisible(c) => {}
            // Needed inside of words of some languages.
            '\u{200c}' | '\u{200d}' if !previous.is_some_and(|c| c.is_alphabetic() || is_mark(c)) => {}
            c if is_mark(c) => {
                marks += 1;
                if previous.is_none() {
                    result.push('\u{25cc}');
                }
                if marks <= MAX_MARKS {
                    result.push(c);
                }
                continue;
            }
            c => result.push(c),
        }
        marks = 0;
    }
    result
}

/// Reorders or hides text.
fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{61c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{180e}'
            | '\u{200b}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

/// JSON as it is for every program that reads it, but a terminal shows what is in there instead of obeying it.
pub fn escape_hidden(json: &str) -> String {
    let mut result = String::with_capacity(json.len());
    for c in json.chars() {
        // The formatter has escaped the first of them itself, all but its own line breaks.
        if c != '\n' && (c.is_control() || is_invisible(c) || matches!(c, '\u{2028}' | '\u{2029}')) {
            c.encode_utf16(&mut [0; 2]).iter().for_each(|unit| result.push_str(&format!("\\u{unit:04x}")));
        } else {
            result.push(c);
        }
    }
    result
}

/// Takes no column of its own.
pub fn is_mark(c: char) -> bool {
    c.width() == Some(0)
}

/// Terminals disagree about marks such as the vowels of Bengali: some give them a column of their
/// own. This is the most that any of them uses.
pub fn widest(text: &str) -> usize {
    text.chars()
        .map(|c| if matches!(c, '\u{200c}'..='\u{200e}') { 0 } else { c.width().unwrap_or(0).max(1) })
        .sum()
}

/// Character by character, as terminals count.
pub fn width(text: &str) -> usize {
    text.chars().filter_map(UnicodeWidthChar::width).sum()
}

/// Cuts or pads to exactly `width` terminal columns.
pub fn fit(text: &str, columns: usize) -> String {
    let mut fitted = cut(text, columns);
    let used = width(&fitted);
    fitted.extend(std::iter::repeat_n(' ', columns.saturating_sub(used)));
    fitted
}

pub fn cut(text: &str, columns: usize) -> String {
    cut_with(text, columns, "…")
}

pub fn cut_with(text: &str, columns: usize, ellipsis: &str) -> String {
    if width(text) <= columns {
        return text.to_owned();
    }
    if columns == 0 {
        return String::new();
    }
    format!("{}{ellipsis}", &text[..prefix(text, columns - 1)])
}

/// Keeps the end of a file name, which tells what it is.
pub fn cut_middle(text: &str, columns: usize, ellipsis: &str) -> String {
    if width(text) <= columns {
        return text.to_owned();
    }
    if columns < 8 {
        return cut_with(text, columns, ellipsis);
    }
    let end = ((columns - 1) / 3).min(16);
    let start = columns - 1 - end;
    let mut from = text.len();
    let mut used = 0;
    for (index, c) in text.char_indices().rev() {
        used += c.width().unwrap_or(0);
        if used > end {
            break;
        }
        // A mark belongs to the letter before it.
        if !is_mark(c) {
            from = index;
        }
    }
    format!("{}{ellipsis}{}", &text[..prefix(text, start)], &text[from..])
}

/// Bytes that fit into `columns`.
pub fn prefix(text: &str, columns: usize) -> usize {
    let mut used = 0;
    for (index, c) in text.char_indices() {
        used += c.width().unwrap_or(0);
        if used > columns {
            return index;
        }
    }
    text.len()
}

/// Lines of at most `columns`, broken between words where possible.
pub fn wrap(text: &str, columns: usize) -> Vec<String> {
    let columns = columns.max(2);
    let mut lines = Vec::new();
    let mut rest = text.trim();
    while width(rest) > columns {
        let end = prefix(rest, columns);
        let ends_with_word = rest[end..].starts_with(' ');
        let split = if ends_with_word { Some(end) } else { rest[..end].rfind(' ') };
        let split = split.filter(|&split| split > 0).unwrap_or(end);
        lines.push(rest[..split].trim_end().to_owned());
        rest = rest[split..].trim_start();
    }
    lines.push(rest.to_owned());
    lines
}

/// For JSON. A name and password in the address are for its server alone.
pub fn without_password(info: DownloadInfo) -> DownloadInfo {
    DownloadInfo { url: mask(&info.url), ..info }
}

pub fn percent(info: &DownloadInfo) -> String {
    info.fraction().map_or_else(|| "  - ".into(), |fraction| format!("{:3.0}%", (fraction * 100.0).floor()))
}

pub fn priority_name(priority: Priority) -> &'static str {
    match priority {
        Priority::High => "High",
        Priority::Normal => "Normal",
        Priority::Low => "Low",
    }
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
    let name_width = names.iter().map(|name| width(name)).max().unwrap_or(0).clamp(4, 48);
    writeln!(out, "{:>id_width$}  DONE  {}  STATUS", "ID", fit("NAME", name_width))?;
    for (info, name) in downloads.iter().zip(&names) {
        let done = if info.state == DownloadState::Cancelled { "  - ".into() } else { percent(info) };
        write!(out, "{:>id_width$}  {done}  {}  {}", info.id, fit(name, name_width), describe(info))?;
        if info.priority != Priority::Normal && !info.state.is_finished() {
            write!(out, " · {} priority", priority_name(info.priority))?;
        }
        if info.verified {
            write!(out, " · Verified")?;
        }
        writeln!(out)?;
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
        let mut info = DownloadInfo {
            id,
            url: "https://example.com/a".into(),
            filename: filename.into(),
            directory: "/tmp".into(),
            state,
            total,
            downloaded,
            error,
            ..DownloadInfo::default()
        };
        describe_again(&mut info);
        info
    }

    /// As the engine does after every change.
    pub fn describe_again(info: &mut DownloadInfo) {
        info.text = display_text(&TextInput {
            state: info.state,
            total: info.total,
            downloaded: info.downloaded,
            speed: info.speed,
            eta_seconds: info.eta_seconds,
            error: info.error.as_deref(),
            uploaded: info.uploaded,
            upload_speed: info.upload_speed,
            note: None,
        });
    }

    #[test]
    fn columns_line_up_with_wide_characters() {
        let mut downloads = [
            info(1, "a.iso", DownloadState::Completed, 80_000_000, Some(80_000_000)),
            info(12, "日本語.zip", DownloadState::Paused, 999, Some(1000)),
            info(13, "b", DownloadState::Failed, 0, None),
            info(14, "c", DownloadState::Downloading, 5000, None),
        ];
        downloads[0].verified = true;
        downloads[1].priority = Priority::High;
        let mut out = Vec::new();
        table(&downloads, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "ID  DONE  NAME        STATUS\n \
             1  100%  a.iso       Completed · 80.0 MB · Verified\n\
             12   99%  日本語.zip  Paused · 999 B of 1.0 kB · High priority\n\
             13    -   b           Failed: server returned 404 Not Found\n\
             14    -   c           Downloading · 5.0 kB · 0 B/s\n"
        );
    }

    #[test]
    fn hostile_names_cannot_drive_the_terminal() {
        assert_eq!(clean("a\x1b[2Jb\n\u{202e}gpj.exe"), "a\u{fffd}[2Jb\u{fffd}gpj.exe");
        assert_eq!(clean("a\u{9b}2Jb\u{7f}\u{2028}"), "a\u{fffd}2Jb\u{fffd}\u{fffd}");
        assert_eq!(clean("hid\u{200b}den\u{e0041}\u{3164}"), "hidden");
        let towering = format!("e{}x", "\u{301}".repeat(500));
        assert_eq!(clean(&towering), format!("e{}x", "\u{301}".repeat(MAX_MARKS)));
        assert_eq!(clean("\u{301}a"), "\u{25cc}\u{301}a");
    }

    #[test]
    fn json_stays_the_same_and_drives_no_terminal() {
        let text = "a\u{9b}2J\u{7f}\u{202e}gpj\u{2028}\u{e0041} 日本語\n\u{1b}";
        let escaped = escape_hidden(&serde_json::to_string_pretty(&[text]).unwrap());
        assert!(!escaped.contains(|c: char| c != '\n' && (c.is_control() || is_invisible(c))), "{escaped}");
        assert!(escaped.contains("日本語") && escaped.contains("\\u009b"), "{escaped}");
        assert_eq!(serde_json::from_str::<[String; 1]>(&escaped).unwrap(), [text]);
    }

    #[test]
    fn joiners_stay_where_a_language_needs_them() {
        assert_eq!(clean("می\u{200c}خواهم"), "می\u{200c}خواهم");
        assert_eq!(clean("ক্\u{200d}ষ"), "ক্\u{200d}ষ");
        assert_eq!(clean("👨\u{200d}👩\u{200d}👧.png"), "👨👩👧.png");
        assert_eq!(clean("☕\u{fe0f} 👍\u{1f3fd}"), "☕ 👍");
    }

    #[test]
    fn text_is_cut_to_columns() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("日本語", 4), "日… ");
        assert_eq!(fit("abc", 0), "");
    }

    #[test]
    fn names_keep_their_end() {
        assert_eq!(cut_middle("ubuntu-26.04-desktop-amd64.iso", 20, "…"), "ubuntu-26.04-…64.iso");
        assert_eq!(cut_middle("short.iso", 20, "…"), "short.iso");
        for columns in 0..24 {
            assert!(width(&cut_middle("日本語日本語日本語日本語.tar.gz", columns, "…")) <= columns);
        }
    }

    #[test]
    fn text_wraps_between_words() {
        assert_eq!(wrap("the server is busy", 10), ["the server", "is busy"]);
        assert_eq!(wrap("https://example.com/a b", 10), ["https://ex", "ample.com/", "a b"]);
        assert_eq!(wrap("", 10), [""]);
        assert!(wrap(&"日本 ".repeat(20), 7).iter().all(|line| width(line) <= 7));
    }
}
