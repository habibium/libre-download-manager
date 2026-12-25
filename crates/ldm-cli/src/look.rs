//! What the terminal can show, and text that carries a meaning instead of a colour.

use std::borrow::Cow;
use std::env;

use ldm_ipc::types::{DownloadState, Priority};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyphs {
    Unicode,
    /// The console of Linux, whose fonts have little more than code page 437.
    Console,
    Ascii,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub glyphs: Glyphs,
    /// The 16 colours that the user has chosen for the terminal.
    pub color: bool,
    /// Bold and faint.
    pub attributes: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Ink {
    #[default]
    Plain,
    Strong,
    Faint,
    Accent,
    /// What is sent, next to what is received.
    Second,
    Good,
    Warn,
    Bad,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub ink: Ink,
}

pub type Line = Vec<Span>;

pub fn span(text: impl Into<String>, ink: Ink) -> Span {
    Span { text: text.into(), ink }
}

/// Adds to the last span if it has the same ink.
pub fn push(line: &mut Line, text: &str, ink: Ink) {
    match line.last_mut() {
        Some(last) if last.ink == ink => last.text.push_str(text),
        _ => line.push(span(text, ink)),
    }
}

impl Look {
    /// For a full screen, where the caller knows that there is a terminal.
    pub fn of_terminal() -> Self {
        Self::detect(true, |name| env::var(name).ok().filter(|value| !value.is_empty()))
    }

    pub fn of_output(is_terminal: bool) -> Self {
        Self::detect(is_terminal, |name| env::var(name).ok().filter(|value| !value.is_empty()))
    }

    fn detect(is_terminal: bool, variable: impl Fn(&str) -> Option<String>) -> Self {
        let term = variable("TERM").unwrap_or_default();
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"].into_iter().find_map(&variable).unwrap_or_default();
        let locale = locale.to_ascii_lowercase();
        let glyphs = if !cfg!(windows) && !locale.contains("utf-8") && !locale.contains("utf8") {
            Glyphs::Ascii
        } else if is_terminal && term == "linux" {
            Glyphs::Console
        } else {
            Glyphs::Unicode
        };
        let attributes = is_terminal && term != "dumb";
        let monochrome = term.starts_with("vt") || term.ends_with("-m") || term.ends_with("-mono");
        Self { glyphs, attributes, color: attributes && !monochrome && variable("NO_COLOR").is_none() }
    }

    pub fn pick(self, unicode: &'static str, console: &'static str, ascii: &'static str) -> &'static str {
        match self.glyphs {
            Glyphs::Unicode => unicode,
            Glyphs::Console => console,
            Glyphs::Ascii => ascii,
        }
    }

    /// Marks where text was cut off.
    pub fn ellipsis(self) -> &'static str {
        self.pick("…", "~", "~")
    }

    /// Replaces what the terminal cannot show.
    pub fn text(self, text: &str) -> Cow<'_, str> {
        if self.glyphs == Glyphs::Unicode || text.is_ascii() {
            return Cow::Borrowed(text);
        }
        let mut result = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                '…' => result.push_str("..."),
                '“' | '”' => result.push('"'),
                '’' => result.push('\''),
                '·' if self.glyphs == Glyphs::Ascii => result.push('-'),
                c if self.glyphs == Glyphs::Ascii && !c.is_ascii() => result.push('?'),
                c => result.push(c),
            }
        }
        Cow::Owned(result)
    }

    pub fn state(self, state: DownloadState) -> (&'static str, Ink) {
        use DownloadState::*;
        match state {
            Queued => (self.pick("○", "○", "o"), Ink::Faint),
            Connecting => (self.pick("↓", "↓", "v"), Ink::Faint),
            Downloading => (self.pick("↓", "↓", "v"), Ink::Accent),
            Retrying => (self.pick("↻", "!", "~"), Ink::Warn),
            Checking | Processing => (self.pick("≡", "≡", "="), Ink::Accent),
            Paused => (self.pick("‖", "║", "|"), Ink::Plain),
            Seeding => (self.pick("↑", "↑", "^"), Ink::Second),
            Completed => (self.pick("✓", "√", "*"), Ink::Good),
            Failed => (self.pick("✗", "!", "!"), Ink::Bad),
            Cancelled => (self.pick("×", "x", "x"), Ink::Faint),
        }
    }

    /// Empty for the normal one.
    pub fn priority(self, priority: Priority) -> &'static str {
        match priority {
            Priority::High => self.pick("▲", "▲", "+"),
            Priority::Normal => "",
            Priority::Low => self.pick("▼", "▼", "-"),
        }
    }

    /// With escape sequences, if the output takes them.
    pub fn paint(self, line: &Line) -> String {
        let mut result = String::new();
        for span in line {
            let code = match span.ink {
                Ink::Plain => "",
                Ink::Strong => "1",
                Ink::Faint => "2",
                Ink::Accent => "36",
                Ink::Second => "35",
                Ink::Good => "32",
                Ink::Warn => "33",
                Ink::Bad => "31",
            };
            let text = self.text(&span.text);
            let shown = if code.len() == 1 { self.attributes } else { self.color };
            if code.is_empty() || !shown || span.text.trim().is_empty() {
                result.push_str(&text);
            } else {
                result.push_str(&format!("\x1b[{code}m{text}\x1b[0m"));
            }
        }
        result.truncate(result.trim_end().len());
        result
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const UNICODE: Look = Look { glyphs: Glyphs::Unicode, color: true, attributes: true };
    pub const ASCII: Look = Look { glyphs: Glyphs::Ascii, color: false, attributes: false };

    fn detect(is_terminal: bool, variables: &[(&str, &str)]) -> Look {
        Look::detect(is_terminal, |name| {
            variables.iter().find(|(known, _)| *known == name).map(|(_, value)| value.to_string())
        })
    }

    #[test]
    #[cfg(unix)]
    fn the_environment_decides() {
        let xterm = ("TERM", "xterm-256color");
        assert_eq!(detect(true, &[xterm, ("LANG", "en_GB.UTF-8")]), UNICODE);
        assert_eq!(detect(true, &[xterm, ("LANG", "en_GB.UTF-8"), ("LC_ALL", "C")]).glyphs, Glyphs::Ascii);
        assert_eq!(detect(true, &[xterm]).glyphs, Glyphs::Ascii);
        assert_eq!(detect(true, &[("TERM", "linux"), ("LANG", "C.utf8")]).glyphs, Glyphs::Console);
        let plain = detect(true, &[xterm, ("LANG", "C.UTF-8"), ("NO_COLOR", "1")]);
        assert_eq!((plain.color, plain.attributes), (false, true));
        assert!(!detect(true, &[("TERM", "vt100")]).color);
        assert!(!detect(true, &[("TERM", "dumb")]).attributes);
    }

    #[test]
    fn pipes_get_no_escape_sequences() {
        let look = detect(false, &[("TERM", "xterm"), ("LANG", "C.UTF-8")]);
        assert_eq!(look.paint(&vec![span("a", Ink::Accent), span(" b  ", Ink::Strong)]), "a b");
        assert_eq!(UNICODE.paint(&vec![span("a", Ink::Accent)]), "\x1b[36ma\x1b[0m");
    }

    #[test]
    fn everything_stays_legible_without_unicode() {
        assert_eq!(ASCII.text("Connecting… · “日本.iso”"), "Connecting... - \"??.iso\"");
    }
}
