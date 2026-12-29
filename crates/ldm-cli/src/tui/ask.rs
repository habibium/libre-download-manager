//! A question with one line for the answer.

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent};
use ldm_ipc::types::{DownloadId, Settings, format};
use ratatui_core::layout::Rect;

use super::app::Command;
use super::canvas::Canvas;
use super::form::expand;
use super::input::Input;
use super::view::{centered, draw_input};
use crate::calendar;
use crate::look::Ink;
use crate::output::{clean, wrap};
use crate::settings::Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Limit(DownloadId),
    Rename(DownloadId),
    Move(DownloadId),
    NewLink(DownloadId),
    StartAt(DownloadId),
    Setting(Key),
    /// The address of a page with links.
    Page,
}

#[derive(Debug)]
pub struct Ask {
    pub about: About,
    pub input: Input,
    pub error: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Reply {
    Stay,
    Close,
    Call(Command),
    Page(String),
}

impl Ask {
    pub fn new(about: About, text: &str) -> Self {
        let input = if let About::Rename(_) = about { Input::file_name(text) } else { Input::new(text) };
        Self { about, input, error: None }
    }

    fn title(&self) -> &'static str {
        match self.about {
            About::Limit(_) => "Speed limit",
            About::Rename(_) => "Rename",
            About::Move(_) => "Move to folder",
            About::NewLink(_) => "New link",
            About::StartAt(_) => "Start at",
            About::Setting(key) => key.label(),
            About::Page => "Links on a page",
        }
    }

    /// Stands in the empty field.
    fn hint(&self) -> &'static str {
        match self.about {
            About::Limit(_) => "None. Such as 500k or 1.5M",
            About::StartAt(_) => "02:00",
            About::NewLink(_) | About::Page => "https://",
            About::Rename(_) | About::Move(_) | About::Setting(_) => "",
        }
    }

    fn help(&self) -> &'static str {
        match self.about {
            About::Limit(_) => "",
            About::Rename(_) => "The ending stays if you leave it out.",
            About::Move(_) => "What is there already goes along.",
            About::NewLink(_) => "If it leads to the same file, the download goes on where it was.",
            About::StartAt(_) => calendar::MOMENTS,
            About::Setting(key) => key.help(),
            About::Page => "Shows the files, pictures and videos that the page leads to, for you to choose.",
        }
    }

    /// What Enter does.
    pub fn action(&self) -> &'static str {
        match self.about {
            About::Limit(_) => "Set the limit",
            About::Rename(_) => "Rename",
            About::Move(_) => "Move",
            About::NewLink(_) => "Go on",
            About::StartAt(_) => "Plan",
            About::Setting(_) => "Save",
            About::Page => "Look",
        }
    }

    pub fn key(&mut self, key: KeyEvent, settings: Option<&Settings>) -> Reply {
        self.error = None;
        match key.code {
            KeyCode::Esc => Reply::Close,
            KeyCode::Enter => self.submit(settings).unwrap_or_else(|error| {
                self.error = Some(error);
                Reply::Stay
            }),
            _ => {
                self.input.key(key);
                Reply::Stay
            }
        }
    }

    fn submit(&self, settings: Option<&Settings>) -> Result<Reply, String> {
        let text = self.input.text.trim();
        let needs = |message: &str| if text.is_empty() { Err(message.to_owned()) } else { Ok(()) };
        let command = match self.about {
            About::Limit(id) if text.is_empty() => Command::SetLimit(id, 0),
            About::Limit(id) => {
                let limit = format::parse_speed(text).ok_or("Type a speed such as 500k or 1.5M.")?;
                Command::SetLimit(id, limit)
            }
            About::Rename(id) => {
                needs("Type a name.")?;
                Command::Relocate { id, filename: Some(text.into()), directory: None }
            }
            About::Move(id) => {
                let directory = Some(absolute(text)?);
                Command::Relocate { id, filename: None, directory }
            }
            About::NewLink(id) => {
                needs("Type or paste the new link.")?;
                Command::Renew(id, text.into())
            }
            About::StartAt(id) => Command::StartAt(id, Some(calendar::parse_moment(text, calendar::now())?)),
            About::Setting(key) => {
                let settings = settings.ok_or("The download engine is not there yet.")?;
                // An empty field means none of it, whatever that is called here.
                let nothing = ["none", "off", "unlimited", "any"].iter().filter(|_| text.is_empty());
                let mut patches = nothing.map(|word| key.patch(word, settings));
                let mut patch = match patches.find(Result::is_ok) {
                    Some(patch) => patch?,
                    None => key.patch(text, settings)?,
                };
                if let Some(directory) = &mut patch.download_dir {
                    *directory = absolute(text)?;
                }
                Command::Update(Box::new(patch))
            }
            About::Page => {
                needs("Type or paste the address of a page.")?;
                return Ok(Reply::Page(text.into()));
            }
        };
        Ok(Reply::Call(command))
    }

    pub fn draw(&self, canvas: &mut Canvas<'_>, screen: Rect) {
        let width = screen.width.min(if matches!(self.about, About::Limit(_)) { 50 } else { 72 });
        let room = usize::from(width.saturating_sub(4));
        let (below, ink) = match &self.error {
            Some(error) => (wrap(&clean(error), room), Ink::Bad),
            None => (wrap(self.help(), room), Ink::Faint),
        };
        let height = (below.len() as u16 + 4).min(screen.height);
        let inside = canvas.frame(centered(screen, width, height), self.title());
        draw_input(canvas, Rect { y: inside.y + 1, height: 1, ..inside }, &self.input, true, self.hint());
        for (y, line) in (inside.y + 2..inside.bottom()).zip(&below) {
            canvas.text(inside.x, y, inside.width, line, ink);
        }
    }
}

fn absolute(text: &str) -> Result<PathBuf, String> {
    let folder = expand(text);
    if folder.is_absolute() { Ok(folder) } else { Err("The folder has to start with / or ~.".into()) }
}
