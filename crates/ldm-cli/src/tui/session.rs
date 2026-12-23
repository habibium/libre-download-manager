//! Borrows the terminal and gives it back, whatever happens.

use std::io::{self, Write};
use std::panic;
use std::process;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::terminal::{disable_raw_mode, enable_raw_mode};

/// Second screen, no wrapping at the edge, marked pastes.
const ENTER: &[u8] = b"\x1b[?1049h\x1b[?7l\x1b[?2004h\x1b[H\x1b[2J";
/// Also clears, for terminals without a second screen.
const LEAVE: &[u8] = b"\x1b[?2026l\x1b[?2004l\x1b[?7h\x1b[0m\x1b[H\x1b[2J\x1b[?1049l\x1b[?25h";

static IS_ACTIVE: AtomicBool = AtomicBool::new(false);

/// While this lives, the terminal is ours.
pub struct Session(());

impl Session {
    pub fn enter() -> io::Result<Self> {
        static HOOK: Once = Once::new();
        HOOK.call_once(|| {
            let report = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                leave();
                report(info);
                // In every thread: nobody could use the rest without it.
                process::exit(101);
            }));
        });
        resume()?;
        Ok(Self(()))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        leave();
    }
}

pub fn resume() -> io::Result<()> {
    IS_ACTIVE.store(true, Ordering::SeqCst);
    let entered = enable_raw_mode().and_then(|()| {
        let mut out = io::stdout().lock();
        out.write_all(ENTER)?;
        capture_mouse(&mut out, true)?;
        out.flush()
    });
    if entered.is_err() {
        leave();
    }
    entered
}

/// Safe to call at any time and more than once.
pub fn leave() {
    if !IS_ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    // A thread that panicked while it was drawing still holds the lock of `stdout`, which lets the
    // same thread in again.
    let mut out = io::stdout().lock();
    let _ = capture_mouse(&mut out, false);
    let _ = out.write_all(LEAVE);
    let _ = out.flush();
    let _ = disable_raw_mode();
}

/// Buttons and the wheel only: every movement would wake us up.
#[cfg(unix)]
fn capture_mouse(out: &mut impl Write, on: bool) -> io::Result<()> {
    out.write_all(if on { b"\x1b[?1000h\x1b[?1006h" } else { b"\x1b[?1006l\x1b[?1000l" })
}

#[cfg(windows)]
fn capture_mouse(out: &mut impl Write, on: bool) -> io::Result<()> {
    use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
    use crossterm::execute;

    if on { execute!(out, EnableMouseCapture) } else { execute!(out, DisableMouseCapture) }
}
