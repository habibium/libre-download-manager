//! Passwords: asking for them without showing them, and hiding them in addresses.

use std::io::{self, IsTerminal, Write};

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

use crate::Error;

const HIDDEN: &str = "***";

/// Where the password in an address is.
fn password_in(address: &str) -> Option<std::ops::Range<usize>> {
    let start = address.find("://").map_or(0, |at| at + 3);
    let end = address[start..].find(['/', '?', '#']).map_or(address.len(), |at| start + at);
    let at = start + address[start..end].rfind('@')?;
    let colon = start + address[start..at].find(':')?;
    Some(colon + 1..at)
}

/// "socks5h://ada:***@proxy.example"
pub fn mask(address: &str) -> String {
    let mut masked = address.to_owned();
    if let Some(password) = password_in(address).filter(|password| !password.is_empty()) {
        masked.replace_range(password, HIDDEN);
    }
    masked
}

/// Takes back what [`mask`] did, if nothing else was changed.
pub fn unmask(address: &str, known: &str) -> Result<String, String> {
    if address == mask(known) {
        return Ok(known.to_owned());
    }
    match password_in(address) {
        Some(password) if &address[password.clone()] == HIDDEN => {
            Err("Type the password again, because the address is another one".into())
        }
        _ => Ok(address.to_owned()),
    }
}

/// `name@host` without a password, with the place for one.
pub fn lacks_password(address: &str) -> Option<usize> {
    let start = address.find("://").map_or(0, |at| at + 3);
    let end = address[start..].find(['/', '?', '#']).map_or(address.len(), |at| start + at);
    let at = start + address[start..end].rfind('@')?;
    (!address[start..at].contains(':')).then_some(at)
}

/// For the part before the `@` of an address.
pub fn escape(password: &str) -> String {
    let mut escaped = String::with_capacity(password.len());
    for byte in password.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => escaped.push(byte.into()),
            _ => escaped.push_str(&format!("%{byte:02X}")),
        }
    }
    escaped
}

/// Whether there is somebody to ask.
pub fn can_ask() -> bool {
    io::stdin().is_terminal() && io::stderr().is_terminal()
}

pub fn ask(question: &str) -> Result<String, Error> {
    eprint!("{question}");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_owned())
}

pub fn confirm(question: &str) -> Result<bool, Error> {
    let answer = ask(&format!("{question} [y/N] "))?;
    Ok(matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes"))
}

pub fn ask_password(question: &str) -> Result<String, Error> {
    eprint!("{question}");
    io::stderr().flush()?;
    enable_raw_mode()?;
    let answer = read_hidden();
    disable_raw_mode()?;
    eprintln!();
    answer?.ok_or_else(|| Error::Failed("nothing was changed".into()))
}

/// `None` if the user gave up. Raw mode leaves Ctrl+C to us, so the terminal cannot stay without an echo.
fn read_hidden() -> io::Result<Option<String>> {
    let mut password = String::new();
    loop {
        let Event::Key(key) = read()? else { continue };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Enter => return Ok(Some(password)),
            KeyCode::Esc => return Ok(None),
            KeyCode::Char('c' | 'd') if control => return Ok(None),
            KeyCode::Char('u') if control => password.clear(),
            KeyCode::Backspace => drop(password.pop()),
            // Some keyboards produce letters with both of them.
            KeyCode::Char(c) if !control || key.modifiers.contains(KeyModifiers::ALT) => password.push(c),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_in_addresses_are_hidden() {
        for (address, masked) in [
            ("socks5h://ada:secret@proxy.example:1080", "socks5h://ada:***@proxy.example:1080"),
            ("http://ada:p@ss:word@proxy.example/", "http://ada:***@proxy.example/"),
            ("http://ada@proxy.example", "http://ada@proxy.example"),
            ("http://proxy.example:8080", "http://proxy.example:8080"),
            ("https://e.example/a:b@c", "https://e.example/a:b@c"),
            ("ftp://ada:secret@e.example/x", "ftp://ada:***@e.example/x"),
            ("ada:secret@proxy.example", "ada:***@proxy.example"),
            ("", ""),
        ] {
            assert_eq!(mask(address), masked);
        }
    }

    #[test]
    fn a_hidden_password_stays_with_its_address() {
        let known = "http://ada:secret@proxy.example:8080";
        assert_eq!(unmask("http://ada:***@proxy.example:8080", known).as_deref(), Ok(known));
        assert_eq!(
            unmask("http://bob:new@proxy.example", known).as_deref(),
            Ok("http://bob:new@proxy.example")
        );
        assert!(unmask("http://ada:***@other.example", known).is_err());
    }

    #[test]
    fn missing_passwords_have_a_place() {
        let address = "socks5h://ada@proxy.example:1080";
        let at = lacks_password(address).unwrap();
        assert_eq!(&address[..at], "socks5h://ada");
        assert_eq!(lacks_password("http://proxy.example:1080"), None);
        assert_eq!(lacks_password("http://a:b@proxy.example"), None);
        assert_eq!(escape("p@s:s/ü"), "p%40s%3As%2F%C3%BC");
    }
}
