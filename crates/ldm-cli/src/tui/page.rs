//! Everything that a web page leads to, with check boxes.

use crossterm::event::{KeyCode, KeyEvent};
use ldm_ipc::types::{AddRequest, Link, LinkKind, PageLinks, Settings};
use ratatui_core::layout::Rect;

use super::canvas::Canvas;
use super::input::Input;
use super::picks::{Pick, Picks};
use super::view::{centered, draw_input};
use crate::links::{holds, kind_name, name, request};
use crate::look::Ink;
use crate::output::{clean, wrap};
use crate::secret::mask;
use crate::video::file_name;

#[derive(Debug)]
pub struct Page {
    pub url: String,
    state: State,
    search: Input,
    is_searching: bool,
}

#[derive(Debug)]
enum State {
    Looking,
    Failed(String),
    Found(Box<Found>),
}

#[derive(Debug)]
struct Found {
    title: String,
    links: Vec<Link>,
    /// Of each link, in a word.
    kinds: Vec<String>,
    picks: Picks,
    /// What is on the page, in the order of the page.
    types: Vec<String>,
    /// One of them, or all.
    chosen_type: Option<usize>,
    error: Option<&'static str>,
}

pub enum Outcome {
    Stay,
    Close,
    Add(Vec<AddRequest>),
}

impl Page {
    pub fn new(url: String) -> Self {
        Self { url, state: State::Looking, search: Input::default(), is_searching: false }
    }

    pub fn looked_at(&mut self, url: &str, answer: Result<PageLinks, String>, settings: &Settings) {
        if url != self.url || !matches!(self.state, State::Looking) {
            return;
        }
        self.state = match answer {
            Err(message) => State::Failed(message),
            Ok(page) if page.links.is_empty() => State::Failed("This page leads nowhere.".into()),
            Ok(page) => State::Found(Box::new(Found::new(page, settings))),
        };
    }

    pub fn paste(&mut self, text: &str) {
        if self.is_searching {
            self.search.insert(text.trim());
            self.filter();
        }
    }

    pub fn click(&mut self, line: usize) {
        if let State::Found(found) = &mut self.state {
            found.picks.click(line);
        }
    }

    fn filter(&mut self) {
        let State::Found(found) = &mut self.state else { return };
        let text = self.search.text.trim();
        let wanted = found.chosen_type.and_then(|index| found.types.get(index));
        let (links, kinds) = (&found.links, &found.kinds);
        found.picks.filter(|index| {
            wanted.is_none_or(|wanted| kinds[index] == *wanted)
                && (text.is_empty() || holds(&links[index], text))
        });
    }

    pub fn key(&mut self, key: KeyEvent, settings: Option<&Settings>) -> Outcome {
        if self.is_searching {
            match key.code {
                KeyCode::Esc => (self.is_searching, self.search) = (false, Input::default()),
                KeyCode::Enter | KeyCode::Tab => self.is_searching = false,
                _ => drop(self.search.key(key)),
            }
            self.filter();
            return Outcome::Stay;
        }
        let State::Found(found) = &mut self.state else {
            let closes = matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q'));
            return if closes { Outcome::Close } else { Outcome::Stay };
        };
        found.error = None;
        if found.picks.key(key) {
            return Outcome::Stay;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return Outcome::Close,
            KeyCode::Char('/') => self.is_searching = true,
            KeyCode::Char('t') => {
                let next = found.chosen_type.map_or(0, |index| index + 1);
                found.chosen_type = (next < found.types.len()).then_some(next);
                self.filter();
            }
            KeyCode::Enter => match settings {
                Some(settings) if !found.picks.chosen().is_empty() => {
                    return Outcome::Add(found.requests(&self.url, settings));
                }
                _ => found.error = Some("Choose at least one link."),
            },
            _ => {}
        }
        Outcome::Stay
    }

    pub fn hints(&self) -> Vec<(&'static str, &'static str, KeyCode)> {
        if self.is_searching {
            return vec![("Enter", "Keep", KeyCode::Enter), ("Esc", "End the search", KeyCode::Esc)];
        }
        match self.state {
            State::Found(_) => vec![
                ("Enter", "Add", KeyCode::Enter),
                ("Space", "Choose", KeyCode::Char(' ')),
                ("*", "All or none", KeyCode::Char('*')),
                ("t", "Type", KeyCode::Char('t')),
                ("/", "Search", KeyCode::Char('/')),
                ("Esc", "Cancel", KeyCode::Esc),
            ],
            State::Looking | State::Failed(_) => vec![("Esc", "Close", KeyCode::Esc)],
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas<'_>, screen: Rect) {
        let width = screen.width.saturating_sub(4).min(100);
        let found = match &mut self.state {
            State::Found(found) => found,
            State::Looking | State::Failed(_) => {
                let text = match &self.state {
                    State::Failed(message) => clean(message),
                    _ => format!("Looking at {}", clean(&mask(&self.url))),
                };
                let lines = wrap(&text, usize::from(width.saturating_sub(4)));
                let height = lines.len() as u16 + 4;
                let inside = canvas.frame(centered(screen, width, height), "Links on a page");
                for (y, line) in (inside.y + 1..inside.bottom()).zip(&lines) {
                    canvas.text(inside.x, y, inside.width, line, Ink::Plain);
                }
                return;
            }
        };
        // As high as all of them need, so that a filter does not make it jump.
        let height = (found.picks.len() as u16).saturating_add(7).clamp(10, screen.height.max(10));
        let inside = canvas.frame(centered(screen, width, height), "Links on a page");
        let title = if found.title.trim().is_empty() { mask(&self.url) } else { found.title.clone() };
        canvas.text(inside.x, inside.y, inside.width, &title, Ink::Strong);
        let line = Rect { y: inside.y + 1, height: 1, ..inside };
        let shown = match found.chosen_type.and_then(|index| found.types.get(index)) {
            Some(name) => format!("{name}, {}", found.picks.shown()),
            None => format!("All types, {}", found.picks.shown()),
        };
        let used = canvas.text(line.x, line.y, line.width, &shown, Ink::Plain);
        if self.is_searching || !self.search.text.is_empty() {
            let x = line.x + used + 3;
            let label = canvas.text(x, line.y, line.right().saturating_sub(x), "Search ", Ink::Plain);
            let field = Rect { x: x + label, width: line.right().saturating_sub(x + label).min(40), ..line };
            draw_input(canvas, field, &self.search, self.is_searching, "");
        }
        let list = Rect { y: inside.y + 3, height: inside.height.saturating_sub(5), ..inside };
        if found.picks.shown() == 0 {
            canvas.text(list.x, list.y, list.width, "Nothing found", Ink::Plain);
        }
        found.picks.draw(canvas, list);
        let bottom = inside.bottom() - 1;
        match found.error {
            Some(error) => canvas.text(inside.x, bottom, inside.width, error, Ink::Bad),
            None => {
                let chosen = found.picks.chosen().len();
                let mut text = format!("{chosen} of {} chosen", found.picks.len());
                if let Some(folder) = file_name(&found.title) {
                    text.push_str(&format!(", for the folder “{}”", clean(&folder)));
                }
                canvas.text(inside.x, bottom, inside.width, &text, Ink::Plain)
            }
        };
    }
}

impl Found {
    fn new(page: PageLinks, settings: &Settings) -> Self {
        let kinds: Vec<String> = page.links.iter().map(|link| kind_name(link, settings)).collect();
        let mut types: Vec<String> = Vec::new();
        for kind in &kinds {
            if !types.contains(kind) {
                types.push(kind.clone());
            }
        }
        // Links to other pages are seldom meant, unless there is nothing else.
        let has_files = page.links.iter().any(|link| link.kind != LinkKind::Page);
        let pick = |(link, kind): (&Link, &String)| {
            let label = clean(link.label.trim());
            let name = name(link);
            Pick {
                name: if label.is_empty() || label == name { name } else { format!("{name} · {label}") },
                note: kind.clone(),
                is_chosen: has_files && link.kind != LinkKind::Page,
            }
        };
        let picks = Picks::new(page.links.iter().zip(&kinds).map(pick).collect());
        let PageLinks { title, links } = page;
        Self { title, links, kinds, picks, types, chosen_type: None, error: None }
    }

    /// Into a folder with the name of the page.
    fn requests(&self, page: &str, settings: &Settings) -> Vec<AddRequest> {
        let template = AddRequest { folder: file_name(&self.title), ..AddRequest::default() };
        let chosen = self.picks.chosen().into_iter();
        chosen.map(|index| request(&self.links[index], &template, page, &settings.media)).collect()
    }
}
