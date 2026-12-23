//! What comes from the terminal and the system, each on a thread of its own.

use std::sync::mpsc::SyncSender;
use std::{io, thread};

use super::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Resized,
    /// Somebody else has asked us to stop for now, such as `kill -TSTP`.
    #[cfg_attr(windows, expect(dead_code))]
    Suspend,
    #[cfg_attr(windows, expect(dead_code))]
    Continued,
    /// With the number of the signal.
    #[cfg_attr(windows, expect(dead_code))]
    End(i32),
}

pub fn listen(messages: &SyncSender<Message>) -> io::Result<()> {
    platform::listen(messages.clone())?;
    let messages = messages.clone();
    thread::Builder::new().name("terminal".into()).spawn(move || {
        let mut reader = platform::Reader::default();
        while let Ok(events) = reader.read() {
            if messages.send(Message::Terminal(events)).is_err() {
                return;
            }
        }
        let _ = messages.send(Message::TerminalLost);
    })?;
    Ok(())
}

#[cfg(unix)]
pub use platform::{ask_to_stop, end_by, stop};

#[cfg(unix)]
mod platform {
    use std::sync::mpsc::SyncSender;
    use std::time::Duration;
    use std::{io, thread};

    use crossterm::event::Event;
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::io::Errno;
    use rustix::process::{Signal as Number, kill_current_process_group};
    use signal_hook::consts::{SIGCONT, SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGTSTP, SIGWINCH};
    use signal_hook::iterator::Signals;
    use signal_hook::low_level::emulate_default_handler;

    use super::Signal;
    use crate::tui::keys::Parser;
    use crate::tui::{Message, session};

    /// A pasted book must not become a single message.
    const MAX_BATCH: usize = 4096;

    /// The main thread may hang in a write to a terminal that takes nothing any more.
    const PATIENCE: Duration = Duration::from_secs(2);

    #[derive(Default)]
    pub struct Reader {
        parser: Parser,
    }

    impl Reader {
        /// Everything that is there, so that what was pasted into a terminal that does not say so
        /// can be told from what was typed. Fails when the terminal is gone.
        pub fn read(&mut self) -> io::Result<Vec<Event>> {
            let mut events = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let patience = if events.is_empty() { self.parser.patience() } else { Some(Duration::ZERO) };
                if !wait(patience)? {
                    if events.is_empty() {
                        events.extend(self.parser.give_up());
                    }
                    if !events.is_empty() {
                        return Ok(events);
                    }
                    continue;
                }
                match rustix::io::read(rustix::stdio::stdin(), &mut buffer) {
                    Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                    Ok(count) => events.extend(self.parser.advance(&buffer[..count])),
                    Err(Errno::INTR | Errno::AGAIN) => {}
                    Err(error) => return Err(error.into()),
                }
                if events.len() > MAX_BATCH {
                    return Ok(events);
                }
            }
        }
    }

    /// Returns whether there is something to read.
    fn wait(patience: Option<Duration>) -> io::Result<bool> {
        let mut terminal = [PollFd::from_borrowed_fd(rustix::stdio::stdin(), PollFlags::IN)];
        let patience = patience.and_then(|time| Timespec::try_from(time).ok());
        match poll(&mut terminal, patience.as_ref()) {
            Ok(0) => return Ok(false),
            // Asks again from the start, which only makes a wait longer.
            Err(Errno::INTR) => return wait(patience.and_then(|time| Duration::try_from(time).ok())),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        let state = terminal[0].revents();
        if state.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(true)
    }

    pub fn listen(messages: SyncSender<Message>) -> io::Result<()> {
        let ends = [SIGTERM, SIGINT, SIGHUP, SIGQUIT];
        let mut signals = Signals::new(ends.into_iter().chain([SIGTSTP, SIGCONT, SIGWINCH]))?;
        thread::Builder::new().name("signals".into()).spawn(move || {
            for number in signals.forever() {
                let signal = match number {
                    SIGWINCH => Signal::Resized,
                    SIGTSTP => Signal::Suspend,
                    SIGCONT => Signal::Continued,
                    number => Signal::End(number),
                };
                if let Signal::End(number) = signal {
                    thread::spawn(move || {
                        thread::sleep(PATIENCE);
                        end_by(number);
                    });
                }
                if messages.send(Message::Signal(signal)).is_err() {
                    return;
                }
            }
        })?;
        Ok(())
    }

    /// Ends the process, so that whoever waits for it learns about the signal.
    pub fn end_by(number: i32) {
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = emulate_default_handler(number);
    }

    /// What Ctrl+Z does elsewhere: the whole job stops, and comes back to us as [`Signal::Suspend`].
    pub fn ask_to_stop() {
        let _ = kill_current_process_group(Number::TSTP);
    }

    /// Returns when the shell lets us go on.
    pub fn stop() -> io::Result<()> {
        session::leave();
        emulate_default_handler(SIGTSTP)?;
        session::resume()
    }
}

#[cfg(windows)]
mod platform {
    use std::io;
    use std::sync::mpsc::SyncSender;
    use std::time::Duration;

    use crossterm::event::{self, Event};

    use crate::tui::Message;

    const MAX_BATCH: usize = 4096;

    #[derive(Default)]
    pub struct Reader;

    impl Reader {
        /// Everything that is there: this console does not mark what is pasted.
        pub fn read(&mut self) -> io::Result<Vec<Event>> {
            let mut events = vec![event::read()?];
            while events.len() < MAX_BATCH && event::poll(Duration::ZERO)? {
                events.push(event::read()?);
            }
            Ok(events)
        }
    }

    pub fn listen(_: SyncSender<Message>) -> io::Result<()> {
        Ok(())
    }
}
