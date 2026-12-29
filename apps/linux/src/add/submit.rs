//! Hands everything in the dialog to the engine, and keeps what it does not accept.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::types::{AddRequest, LinkKind};

use super::AddDialog;
use super::torrent::Source;
use crate::adding::{Item, Outcome, add_all, describe_failures};
use crate::checksum;
use crate::links::{is_web_link, without_password};
use crate::menus::PRIORITIES;
use crate::video::Stage;

/// What stands for an item in the dialog.
enum Origin {
    /// Its line in the text.
    Link(String),
    File(Source),
}

impl AddDialog {
    /// Options for all of them. An error says which one is wrong.
    fn options(&self) -> Result<AddRequest, String> {
        let imp = self.imp();
        let settings = self.settings();
        let connections = imp.connections.get().unwrap().value() as u32;
        let start_at = match imp.later.is_active() {
            true => Some(imp.moment.get().unwrap().get().ok_or("The time to start has passed already")?),
            false => None,
        };
        let mut options = AddRequest {
            directory: imp.folder.borrow().clone(),
            connections: Some(connections).filter(|&connections| connections != settings.connections),
            speed_limit: imp.speed.get().unwrap().get(),
            priority: PRIORITIES.get(imp.priority.selected() as usize).copied().unwrap_or_default(),
            start_paused: imp.paused.is_active(),
            start_at,
            unpack: Some(imp.unpack.is_active()).filter(|&unpack| unpack != settings.unpack),
            ..AddRequest::default()
        };
        if self.is_single() {
            options.filename = Some(imp.name.text().trim().to_owned()).filter(|name| !name.is_empty());
        }
        if self.is_single() && self.video().stage() != Stage::Found {
            options.checksum = checksum::read(&imp.checksum.text())
                .map_err(|problem| format!("The checksum is not complete: {problem}"))?
                .map(|checksum| checksum.value);
            options.mirrors = read_mirrors(&imp.mirrors.text())?;
        }
        Ok(options)
    }

    fn items(&self, options: &AddRequest) -> Vec<(Origin, Item)> {
        let imp = self.imp();
        if self.video().stage() == Stage::Found {
            let requests = self.video().requests(options).into_iter();
            let item = |(name, request): (String, AddRequest)| {
                (Origin::Link(request.url.clone()), Item { name, request })
            };
            return requests.map(item).collect();
        }
        let reading = imp.reading.borrow();
        let (others, many) = (reading.others(), imp.many.get().unwrap());
        let chosen = if others.len() > 1 { many.chosen() } else { (0..others.len()).collect() };
        let is_alone = self.is_single();
        let link = |index: usize| {
            let link = others[index];
            // On its own, it is known by now that there is none.
            let is_video = link.kind == LinkKind::Media && !is_alone;
            let media = is_video.then(|| many.media(&self.settings().media));
            let request = AddRequest { url: link.url.clone(), media, ..options.clone() };
            (Origin::Link(link.url.clone()), Item { name: without_password(&link.url), request })
        };
        let links = chosen.into_iter().map(link);
        let torrents = imp.torrents.borrow();
        let torrents = torrents.iter().map(|torrent| {
            let AddRequest { url, torrent: file, files, .. } = torrent.request();
            let origin = match &torrent.source {
                Source::Link(link) => Origin::Link(link.clone()),
                source => Origin::File(source.clone()),
            };
            let request = AddRequest { url, torrent: file, files, ..options.clone() };
            (origin, Item { name: torrent.name(), request })
        });
        links.chain(torrents).collect()
    }

    pub(super) fn submit(&self) {
        let imp = self.imp();
        if imp.busy.get() || !imp.add_button.is_sensitive() {
            return;
        }
        imp.connections.get().unwrap().update();
        imp.moment.get().unwrap().time.update();
        imp.speed.get().unwrap().commit();
        imp.error.set_visible(false);
        // A text field that is switched off with the focus in it does not notice, and GTK warns.
        self.set_focus(gtk::Widget::NONE);
        self.set_busy(true);
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = dialog)]
            self,
            async move {
                if !dialog.is_ready().await {
                    dialog.set_busy(false);
                    dialog.refresh();
                    return;
                }
                match dialog.options() {
                    Ok(options) => dialog.hand_over(&options).await,
                    Err(message) => {
                        dialog.set_busy(false);
                        dialog.refresh();
                        dialog.imp().options.set_expanded(true);
                        dialog.show_error(&message);
                    }
                }
            }
        ));
    }

    /// Waits until it is known what the links are. False if there is something new for the user to decide.
    async fn is_ready(&self) -> bool {
        self.read().await;
        let was_looking = self.video().stage() == Stage::Looking;
        self.video().settled().await;
        if self.imp().closed.get() {
            return false;
        }
        match self.video().stage() {
            Stage::Found => !(was_looking && self.video().is_playlist()),
            Stage::NeedsPrograms | Stage::Failed | Stage::NoVideo => !was_looking,
            Stage::Idle | Stage::Looking => {
                !self.imp().reading.borrow().links.is_empty() || self.has_torrents()
            }
        }
    }

    fn has_torrents(&self) -> bool {
        !self.imp().torrents.borrow().is_empty()
    }

    async fn hand_over(&self, options: &AddRequest) {
        let imp = self.imp();
        let Some(window) = imp.window.upgrade() else { return };
        let engine = imp.engine.get().unwrap().clone();
        let (origins, items): (Vec<Origin>, Vec<Item>) = self.items(options).into_iter().unzip();
        let total = items.len();
        let progress = |done: usize| {
            if total > 1 {
                imp.note.set_text(&format!("Adding {} of {total}…", done + 1));
                imp.note.set_visible(true);
            }
        };
        let outcome = add_all(&window, &engine, self, items, progress, || imp.closed.get()).await;
        self.finished(&window, &origins, outcome);
    }

    fn finished(&self, window: &crate::window::Window, origins: &[Origin], outcome: Outcome) {
        let imp = self.imp();
        if let Some(id) = outcome.newest {
            window.reveal(id);
        }
        let Outcome { added, left_out, failures, .. } = outcome;
        if failures.is_empty() && (!added.is_empty() || origins.len() != 1 || outcome.newest.is_some()) {
            self.force_close();
            return;
        }
        if imp.closed.get() {
            if let Some(failure) = failures.first() {
                window.show_message(&failure.message);
            }
            return;
        }
        self.set_busy(false);
        if failures.len() < origins.len() && !failures.is_empty() {
            for &index in added.iter().chain(&left_out) {
                if let Origin::File(source) = &origins[index] {
                    self.forget_torrent(source);
                }
            }
            let left = failures.iter().filter_map(|failure| match &origins[failure.index] {
                Origin::Link(link) => Some(link.as_str()),
                Origin::File(_) => None,
            });
            imp.links.buffer().set_text(&left.collect::<Vec<_>>().join("\n"));
        }
        self.refresh();
        if !failures.is_empty() {
            self.show_error(&describe_failures(origins.len(), &failures));
        }
        imp.links.grab_focus();
    }
}

pub(super) fn read_mirrors(text: &str) -> Result<Vec<String>, String> {
    let mirrors: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    match mirrors.iter().find(|mirror| !is_web_link(mirror)) {
        Some(wrong) => Err(format!("“{wrong}” is not a link, so it cannot be a mirror")),
        None => Ok(mirrors),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrors_are_web_links() {
        assert_eq!(read_mirrors(" https://a.test/x\nhttp://b.test/x ").unwrap().len(), 2);
        assert!(read_mirrors("").unwrap().is_empty());
        assert!(read_mirrors("https://a.test/x sftp://b.test/x").unwrap_err().contains("sftp://b.test/x"));
    }
}
