//! The full screen: `ldm` without a command, or `ldm tui`.

mod app;
mod ask;
mod canvas;
mod engine;
mod events;
mod files;
mod form;
mod input;
#[cfg(unix)]
mod keys;
mod menu;
mod options;
mod page;
mod picks;
mod screen;
mod session;
#[cfg(test)]
mod tests;
mod video;
mod view;

use std::io::{self, IsTerminal, Stdout};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crossterm::event::{Event, MouseEvent, MouseEventKind};
use ldm_ipc::types::{EngineEvent, Snapshot};
use ratatui_core::terminal::Terminal;

use crate::look::Look;
use crate::{Error, calendar, platform, torrent};
use app::{Answer, App, Connection, Dirty, Order};
use canvas::Canvas;
use engine::Engine;
#[cfg(unix)]
use events::Signal;
use screen::Screen;
use session::Session;

/// Progress arrives more often than anybody can read.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);
/// The engine notices when more than this waits, and sends everything anew.
const MAX_WAITING: usize = 256;

pub enum Message {
    Terminal(Vec<Event>),
    TerminalLost,
    #[cfg(unix)]
    Signal(Signal),
    Snapshot(Box<Snapshot>),
    Event(Box<EngineEvent>),
    /// Trying again by itself; the text is fit for the user.
    Lost(String),
    Stopped,
    Answer(Box<Answer>),
}

enum End {
    Quit,
    TerminalLost,
    /// With the number of the signal.
    #[cfg(unix)]
    Signal(i32),
}

/// Whether there is somebody to show it to.
pub fn is_possible() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal() && platform::can_redraw()
}

pub fn run(links: Vec<String>) -> Result<(), Error> {
    if !is_possible() {
        let message = "this needs a terminal. 'ldm list' and 'ldm follow' work without one";
        return Err(Error::Failed(message.into()));
    }
    let links = links.iter().map(|link| absolute(link)).collect();
    let (messages, inbox) = mpsc::sync_channel(MAX_WAITING);
    // Before the terminal changes, so that a signal in between cannot leave it that way.
    events::listen(&messages)?;
    let session = Session::enter()?;
    let engine = Engine::start(&messages);
    let mut program = Program {
        app: App::new(Look::of_terminal(), links),
        terminal: Terminal::new(Screen::new(io::stdout()))?,
        engine,
        drawn: None,
    };
    let ended = program.run(&inbox);
    drop(session);

    // Threads that still want to tell something must not wait for us.
    drop(inbox);
    let goes_on = program.app.is_running() && program.app.connection == Connection::Connected;
    program.engine.finish();
    match ended {
        Ok(End::Quit) => {
            if goes_on {
                println!("Downloads continue in the background. 'ldm stop' stops them.");
            }
            Ok(())
        }
        #[cfg(unix)]
        Ok(End::Signal(number)) => {
            events::end_by(number);
            Ok(())
        }
        Ok(End::TerminalLost) => Err(Error::Output(io::ErrorKind::BrokenPipe.into())),
        Err(error) => Err(error.into()),
    }
}

/// The name of a local file, which stays right in the form.
fn absolute(link: &str) -> String {
    let is_file = !link.contains("://") && !torrent::is_magnet(link) && std::path::Path::new(link).is_file();
    let path = is_file.then(|| std::path::absolute(link).ok()).flatten();
    path.and_then(|path| path.to_str().map(str::to_owned)).unwrap_or_else(|| link.to_owned())
}

struct Program {
    app: App,
    terminal: Terminal<Screen<Stdout>>,
    engine: Engine,
    drawn: Option<Instant>,
}

impl Program {
    fn run(&mut self, inbox: &mpsc::Receiver<Message>) -> io::Result<End> {
        loop {
            let mut wake = self.app.tick(Instant::now());
            if let Some(end) = self.carry_out_orders()? {
                return Ok(end);
            }
            let next_frame = self.drawn.map_or(Instant::now(), |drawn| drawn + PROGRESS_INTERVAL);
            match self.app.dirty {
                Dirty::Now => self.draw()?,
                Dirty::Soon if Instant::now() >= next_frame => self.draw()?,
                Dirty::Soon => wake = Some(wake.map_or(next_frame, |wake| wake.min(next_frame))),
                Dirty::No => {}
            }
            // What drawing found out, such as that the details are visible now.
            let after = self.app.tick(Instant::now());
            if !self.app.orders.is_empty() {
                continue;
            }
            wake = [wake, after].into_iter().flatten().min();

            let first = match wake {
                Some(wake) => match inbox.recv_timeout(wake.saturating_duration_since(Instant::now())) {
                    Err(RecvTimeoutError::Timeout) => continue,
                    message => message.map_err(|_| io::ErrorKind::BrokenPipe)?,
                },
                None => inbox.recv().map_err(|_| io::ErrorKind::BrokenPipe)?,
            };
            for message in std::iter::once(first).chain(inbox.try_iter().take(MAX_WAITING)) {
                if let Some(end) = self.receive(message)? {
                    return Ok(end);
                }
            }
        }
    }

    fn receive(&mut self, message: Message) -> io::Result<Option<End>> {
        let now = Instant::now();
        match message {
            Message::Terminal(events) => {
                let is_click = |event: &Event| {
                    matches!(event, Event::Mouse(MouseEvent { kind: MouseEventKind::Down(_), .. }))
                };
                if !events.iter().any(is_click) {
                    self.app.terminal(events, now);
                    return self.carry_out_orders();
                }
                for event in events {
                    // A click must hit what is there after the one before.
                    if is_click(&event) && self.app.dirty == Dirty::Now {
                        self.draw()?;
                    }
                    self.app.terminal(vec![event], now);
                    if let Some(end) = self.carry_out_orders()? {
                        return Ok(Some(end));
                    }
                }
            }
            Message::TerminalLost => return Ok(Some(End::TerminalLost)),
            #[cfg(unix)]
            Message::Signal(Signal::Resized) => self.app.needs_drawing(Dirty::Now),
            #[cfg(unix)]
            Message::Signal(Signal::Continued) => self.start_over()?,
            #[cfg(unix)]
            Message::Signal(Signal::End(number)) => return Ok(Some(End::Signal(number))),
            #[cfg(unix)]
            Message::Signal(Signal::Suspend) => {
                events::stop()?;
                self.start_over()?;
            }
            Message::Snapshot(snapshot) => self.app.snapshot(*snapshot),
            Message::Event(event) => self.app.event(*event),
            Message::Lost(error) => self.app.lost(error),
            Message::Stopped => self.app.stopped(),
            Message::Answer(answer) => self.app.answer(*answer, now),
        }
        Ok(None)
    }

    fn carry_out_orders(&mut self) -> io::Result<Option<End>> {
        for order in std::mem::take(&mut self.app.orders) {
            match self.engine.carry_out(order) {
                Some(Order::Quit) => return Ok(Some(End::Quit)),
                Some(Order::Suspend) => {
                    #[cfg(unix)]
                    events::ask_to_stop();
                }
                Some(Order::Redraw) => self.start_over()?,
                Some(Order::Copy(text)) => {
                    let content = torrent::base64(text.as_bytes());
                    self.terminal.backend_mut().send(format!("\x1b]52;c;{content}\x07").as_bytes())?;
                }
                Some(Order::Open(places)) => {
                    let opened = match places.iter().find(|place| place.exists()) {
                        Some(place) => platform::open(place),
                        None => Err("The file has been moved or deleted".into()),
                    };
                    if let Err(message) = opened {
                        self.app.say(message, true, Instant::now());
                    }
                }
                Some(Order::Browse(page)) => {
                    if let Err(message) = platform::open(&page) {
                        self.app.say(message, true, Instant::now());
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Somebody else may have written to the terminal.
    fn start_over(&mut self) -> io::Result<()> {
        self.terminal.backend_mut().forget();
        self.terminal.clear()?;
        self.app.needs_drawing(Dirty::Now);
        Ok(())
    }

    fn draw(&mut self) -> io::Result<()> {
        let app = &mut self.app;
        self.terminal.draw(|frame| {
            let mut canvas = Canvas::new(frame.buffer_mut(), app.look);
            view::draw(app, &mut canvas, calendar::now());
            app.zones = std::mem::take(&mut canvas.zones);
            if let Some(cursor) = canvas.cursor {
                frame.set_cursor_position(cursor);
            }
        })?;
        app.dirty = Dirty::No;
        self.drawn = Some(Instant::now());
        Ok(())
    }
}
