//! Turns what a terminal sends into events. The reader of `crossterm` loses keys that arrive
//! together with a new window size, and never notices that the terminal is gone.

use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

const PASTE_END: &[u8] = b"\x1b[201~";
/// A lone Escape is a key of its own, unless more follows at once.
const ESCAPE_WAIT: Duration = Duration::from_millis(50);
/// The rest of a sequence may be late on a slow line.
const SEQUENCE_WAIT: Duration = Duration::from_millis(500);
const PASTE_WAIT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Parser {
    /// What is not complete yet.
    rest: Vec<u8>,
    is_pasting: bool,
}

enum Parsed {
    /// The bytes used, and what they mean. Nothing for what we do not know.
    Done(usize, Option<Event>),
    Incomplete,
}

impl Parser {
    pub fn advance(&mut self, bytes: &[u8]) -> Vec<Event> {
        self.rest.extend_from_slice(bytes);
        let mut events = Vec::new();
        let mut at = 0;
        while at < self.rest.len() {
            let rest = &self.rest[at..];
            if self.is_pasting {
                let Some(end) = find(rest, PASTE_END) else { break };
                events.push(Event::Paste(String::from_utf8_lossy(&rest[..end]).into_owned()));
                self.is_pasting = false;
                at += end + PASTE_END.len();
                continue;
            }
            if rest.starts_with(b"\x1b[200~") {
                self.is_pasting = true;
                at += 6;
                continue;
            }
            match parse(rest) {
                Parsed::Done(used, event) => {
                    events.extend(event);
                    at += used;
                }
                Parsed::Incomplete => break,
            }
        }
        self.rest.drain(..at);
        events
    }

    /// How long to wait for the rest of what has begun.
    pub fn patience(&self) -> Option<Duration> {
        match self.rest.as_slice() {
            _ if self.is_pasting => Some(PASTE_WAIT),
            [] => None,
            [0x1b] => Some(ESCAPE_WAIT),
            _ => Some(SEQUENCE_WAIT),
        }
    }

    /// Nothing more has come.
    pub fn give_up(&mut self) -> Option<Event> {
        let rest = std::mem::take(&mut self.rest);
        if std::mem::take(&mut self.is_pasting) {
            return Some(Event::Paste(String::from_utf8_lossy(&rest).into_owned()));
        }
        (rest == [0x1b]).then(|| press(KeyCode::Esc, KeyModifiers::NONE))
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

fn press(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

fn parse(bytes: &[u8]) -> Parsed {
    match bytes {
        [0x1b] => Parsed::Incomplete,
        [0x1b, b'[', rest @ ..] => sequence(rest),
        [0x1b, b'O'] => Parsed::Incomplete,
        [0x1b, b'O', letter, ..] => {
            Parsed::Done(3, named(*letter).map(|code| press(code, KeyModifiers::NONE)))
        }
        // The first one was a key of its own.
        [0x1b, 0x1b, ..] => Parsed::Done(1, Some(press(KeyCode::Esc, KeyModifiers::NONE))),
        [0x1b, rest @ ..] => match parse(rest) {
            Parsed::Done(used, Some(Event::Key(key))) => {
                Parsed::Done(used + 1, Some(press(key.code, key.modifiers | KeyModifiers::ALT)))
            }
            Parsed::Done(used, event) => Parsed::Done(used + 1, event),
            Parsed::Incomplete => Parsed::Incomplete,
        },
        [first, ..] => character(bytes, *first),
        [] => Parsed::Incomplete,
    }
}

fn character(bytes: &[u8], first: u8) -> Parsed {
    let control = |c: u8| Some(press(KeyCode::Char(c.into()), KeyModifiers::CONTROL));
    let event = match first {
        b'\r' => Some(press(KeyCode::Enter, KeyModifiers::NONE)),
        b'\t' => Some(press(KeyCode::Tab, KeyModifiers::NONE)),
        0x7f => Some(press(KeyCode::Backspace, KeyModifiers::NONE)),
        0 => control(b' '),
        1..=26 => control(first - 1 + b'a'),
        27..=31 => control(first - 28 + b'4'),
        _ => {
            let length = match first {
                0..=0x7f => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return Parsed::Done(1, None),
            };
            let Some(bytes) = bytes.get(..length) else {
                let is_begun = bytes[1..].iter().all(|byte| byte & 0xc0 == 0x80);
                return if is_begun { Parsed::Incomplete } else { Parsed::Done(1, None) };
            };
            let c = str::from_utf8(bytes).ok().and_then(|text| text.chars().next());
            let Some(c) = c else { return Parsed::Done(1, None) };
            // Upper case letters come without the key that made them.
            return Parsed::Done(length, Some(press(KeyCode::Char(c), KeyModifiers::NONE)));
        }
    };
    Parsed::Done(1, event)
}

/// What follows `ESC [`.
fn sequence(bytes: &[u8]) -> Parsed {
    // The function keys of the Linux console.
    if let [b'[', rest @ ..] = bytes {
        return match rest {
            [] => Parsed::Incomplete,
            [letter, ..] => {
                let number = letter.wrapping_sub(b'A') + 1;
                let event = (1..=5).contains(&number).then(|| press(KeyCode::F(number), KeyModifiers::NONE));
                Parsed::Done(4, event)
            }
        };
    }
    let Some(end) = bytes.iter().position(|byte| !(0x20..=0x3f).contains(byte)) else {
        return Parsed::Incomplete;
    };
    let last = bytes[end];
    if !(0x40..=0x7e).contains(&last) {
        // Not a sequence after all. Leaves what broke it.
        return Parsed::Done(2 + end, None);
    }
    let used = 2 + end + 1;
    let text = str::from_utf8(&bytes[..end]).unwrap_or_default();
    if let Some(text) = text.strip_prefix('<') {
        return Parsed::Done(used, mouse(text, last == b'M'));
    }
    let mut numbers = text.split(';').map(|part| {
        // Only the first of what `:` separates.
        part.split(':').next().and_then(|part| part.parse::<u32>().ok())
    });
    let (first, second, third) =
        (numbers.next().flatten(), numbers.next().flatten(), numbers.next().flatten());
    let held = modifiers(second.unwrap_or(1));
    let event = match last {
        b'~' if first == Some(27) => third.and_then(coded).map(|code| press(code, held)),
        b'~' => first.and_then(numbered).map(|code| press(code, held)),
        b'u' => first.and_then(coded).map(|code| press(code, held)),
        b'Z' => Some(press(KeyCode::BackTab, KeyModifiers::SHIFT)),
        letter => named(letter).map(|code| press(code, held)),
    };
    Parsed::Done(used, event)
}

fn modifiers(number: u32) -> KeyModifiers {
    let bits = number.saturating_sub(1);
    let mut modifiers = KeyModifiers::NONE;
    for (bit, modifier) in [(1, KeyModifiers::SHIFT), (2, KeyModifiers::ALT), (4, KeyModifiers::CONTROL)] {
        if bits & bit != 0 {
            modifiers |= modifier;
        }
    }
    modifiers
}

fn named(letter: u8) -> Option<KeyCode> {
    Some(match letter {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        // Of the number pad.
        b'M' => KeyCode::Enter,
        b'P'..=b'S' => KeyCode::F(letter - b'P' + 1),
        _ => return None,
    })
}

fn numbered(number: u32) -> Option<KeyCode> {
    Some(match number {
        1 | 7 => KeyCode::Home,
        2 => KeyCode::Insert,
        3 => KeyCode::Delete,
        4 | 8 => KeyCode::End,
        5 => KeyCode::PageUp,
        6 => KeyCode::PageDown,
        11..=15 => KeyCode::F(number as u8 - 10),
        17..=21 => KeyCode::F(number as u8 - 11),
        23 | 24 => KeyCode::F(number as u8 - 12),
        _ => return None,
    })
}

/// By its place in Unicode, as newer terminals do for keys with modifiers.
fn coded(number: u32) -> Option<KeyCode> {
    Some(match char::from_u32(number)? {
        '\r' => KeyCode::Enter,
        '\t' => KeyCode::Tab,
        '\x1b' => KeyCode::Esc,
        '\x7f' | '\x08' => KeyCode::Backspace,
        c if c.is_control() => return None,
        c => KeyCode::Char(c),
    })
}

fn mouse(text: &str, is_pressed: bool) -> Option<Event> {
    let mut numbers = text.split(';').map(|part| part.parse::<u16>().ok());
    let (button, column, row) = (numbers.next()??, numbers.next()??, numbers.next()??);
    let kind = match button & !0b1_1100 {
        0 if is_pressed => MouseEventKind::Down(MouseButton::Left),
        1 if is_pressed => MouseEventKind::Down(MouseButton::Middle),
        2 if is_pressed => MouseEventKind::Down(MouseButton::Right),
        0..=2 => MouseEventKind::Up(MouseButton::Left),
        64 => MouseEventKind::ScrollUp,
        65 => MouseEventKind::ScrollDown,
        _ => return None,
    };
    let (column, row) = (column.checked_sub(1)?, row.checked_sub(1)?);
    Some(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: KeyModifiers = KeyModifiers::NONE;

    fn events(bytes: &[u8]) -> Vec<Event> {
        let mut parser = Parser::default();
        let events = parser.advance(bytes);
        assert!(parser.rest.is_empty(), "{:?}", parser.rest);
        events
    }

    #[test]
    fn letters_and_control_keys() {
        assert_eq!(
            events("aÜ日\r\t\x7f\x03\n".as_bytes()),
            [
                press(KeyCode::Char('a'), NONE),
                press(KeyCode::Char('Ü'), NONE),
                press(KeyCode::Char('日'), NONE),
                press(KeyCode::Enter, NONE),
                press(KeyCode::Tab, NONE),
                press(KeyCode::Backspace, NONE),
                press(KeyCode::Char('c'), KeyModifiers::CONTROL),
                press(KeyCode::Char('j'), KeyModifiers::CONTROL),
            ]
        );
    }

    #[test]
    fn arrows_in_every_dialect() {
        for (bytes, code, modifiers) in [
            (&b"\x1b[A"[..], KeyCode::Up, NONE),
            (b"\x1bOB", KeyCode::Down, NONE),
            (b"\x1b[1;5C", KeyCode::Right, KeyModifiers::CONTROL),
            (b"\x1b[1~", KeyCode::Home, NONE),
            (b"\x1b[8~", KeyCode::End, NONE),
            (b"\x1b[3;3~", KeyCode::Delete, KeyModifiers::ALT),
            (b"\x1b[6~", KeyCode::PageDown, NONE),
            (b"\x1b[Z", KeyCode::BackTab, KeyModifiers::SHIFT),
            (b"\x1b[24~", KeyCode::F(12), NONE),
            (b"\x1b[[A", KeyCode::F(1), NONE),
            (b"\x1bOP", KeyCode::F(1), NONE),
            (b"\x1b\r", KeyCode::Enter, KeyModifiers::ALT),
            (b"\x1b[13;5u", KeyCode::Enter, KeyModifiers::CONTROL),
            (b"\x1b[27;3;13~", KeyCode::Enter, KeyModifiers::ALT),
            (b"\x1bb", KeyCode::Char('b'), KeyModifiers::ALT),
        ] {
            assert_eq!(events(bytes), [press(code, modifiers)], "{bytes:?}");
        }
    }

    #[test]
    fn a_split_sequence_is_no_escape_key() {
        let mut parser = Parser::default();
        assert!(parser.advance(b"\x1b").is_empty());
        assert_eq!(parser.patience(), Some(ESCAPE_WAIT));
        assert!(parser.advance(b"[<0;1").is_empty());
        assert_eq!(parser.patience(), Some(SEQUENCE_WAIT));
        let events = parser.advance(b"2;5Mq");
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], Event::Mouse(MouseEvent { column: 11, row: 4, .. })));
        assert_eq!(parser.patience(), None);
        assert!(parser.advance(&"é".as_bytes()[..1]).is_empty());
        assert_eq!(parser.advance(&"é".as_bytes()[1..]), [press(KeyCode::Char('é'), NONE)]);
    }

    #[test]
    fn escape_alone_is_a_key() {
        let mut parser = Parser::default();
        assert!(parser.advance(b"\x1b").is_empty());
        assert_eq!(parser.give_up(), Some(press(KeyCode::Esc, NONE)));
        assert!(parser.advance(b"\x1b[1;").is_empty());
        assert_eq!(parser.give_up(), None);
        let twice = [press(KeyCode::Esc, NONE), press(KeyCode::Up, NONE)];
        assert_eq!(events(b"\x1b\x1b[A"), twice);
    }

    #[test]
    fn a_paste_is_text_and_nothing_else() {
        let mut parser = Parser::default();
        assert!(parser.advance(b"\x1b[200~a\x1b[Aq\r").is_empty());
        assert!(parser.advance(b"b\x1b[20").is_empty());
        assert_eq!(
            parser.advance(b"1~x"),
            [Event::Paste("a\x1b[Aq\rb".into()), press(KeyCode::Char('x'), NONE)]
        );
        assert!(parser.advance(b"\x1b[200~lost").is_empty());
        assert_eq!(parser.give_up(), Some(Event::Paste("lost".into())));
        assert_eq!(parser.advance(b"q"), [press(KeyCode::Char('q'), NONE)]);
    }

    #[test]
    fn the_unknown_is_swallowed_as_a_whole() {
        assert!(events(b"\x1b[I\x1b[?62;4c\x1b[99~\x1b[<35;1;1M\xff\xc3(").len() == 1);
        assert!(events(b"\x1b[<0;1M\x1b[<0;0;0M\x1b[<64;1;1m").len() <= 1);
        assert_eq!(events(b"\x1b[1\rq"), [press(KeyCode::Enter, NONE), press(KeyCode::Char('q'), NONE)]);
    }
}
