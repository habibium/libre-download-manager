use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{glib, pango};
use ldm_ipc::types::{Peer, TorrentDetails, format};

use crate::widgets::set_text;

/// More would push everything else off the page.
const SHOWN: usize = 6;

#[derive(Default)]
pub struct PeersSection {
    pub root: adw::PreferencesGroup,
    list: gtk::ListBox,
    rows: RefCell<Vec<PeerRow>>,
    more: adw::ButtonRow,
    shows_all: Cell<bool>,
    shown: RefCell<Option<TorrentDetails>>,
}

struct PeerRow {
    root: adw::ActionRow,
    speeds: gtk::Label,
}

impl PeersSection {
    pub fn new() -> Rc<Self> {
        let section = Rc::new(Self::default());
        section.root.set_title("Peers");
        section.list.set_selection_mode(gtk::SelectionMode::None);
        section.list.add_css_class("boxed-list");
        section.list.append(&section.more);
        section.root.add(&section.list);
        section.more.connect_activated(glib::clone!(
            #[weak]
            section,
            move |_| {
                section.shows_all.set(!section.shows_all.get());
                let shown = section.shown.take();
                section.show(shown.as_ref());
            }
        ));
        section
    }

    pub fn show(&self, torrent: Option<&TorrentDetails>) {
        let Some(torrent) = torrent.filter(|torrent| torrent.known_peers > 0 || !torrent.peers.is_empty())
        else {
            return self.root.set_visible(false);
        };
        self.shown.replace(Some(torrent.clone()));
        self.root.set_visible(true);
        let peers = &torrent.peers;
        self.root.set_description(Some(&format!(
            "{} connected of {} known",
            peers.len(),
            torrent.known_peers.max(peers.len() as u32)
        )));
        self.list.set_visible(!peers.is_empty());
        let shown = if self.shows_all.get() { peers.len() } else { peers.len().min(SHOWN) };
        let mut rows = self.rows.borrow_mut();
        while rows.len() > shown {
            self.list.remove(&rows.pop().expect("there are too many").root);
        }
        while rows.len() < shown {
            let row = PeerRow::new();
            self.list.insert(&row.root, rows.len() as i32);
            rows.push(row);
        }
        for (row, peer) in rows.iter().zip(peers) {
            row.show(peer);
        }
        self.more.set_visible(peers.len() > SHOWN);
        self.more.set_title(&if self.shows_all.get() {
            "Show Fewer".to_owned()
        } else {
            format!("Show All {}", peers.len())
        });
    }
}

impl PeerRow {
    fn new() -> Self {
        let speeds = gtk::Label::builder()
            .xalign(1.0)
            .justify(gtk::Justification::Right)
            .ellipsize(pango::EllipsizeMode::End)
            .css_classes(["caption", "numeric"])
            .build();
        let root = adw::ActionRow::builder().use_markup(false).title_lines(1).subtitle_lines(1).build();
        root.add_suffix(&speeds);
        Self { root, speeds }
    }

    fn show(&self, peer: &Peer) {
        self.root.set_title(&peer.address);
        let client = if peer.client.is_empty() { "Unknown program" } else { &peer.client };
        self.root
            .set_subtitle(&format!("{client} · has {:.0}\u{a0}%", peer.progress.clamp(0.0, 1.0) * 100.0));
        set_text(&self.speeds, &speeds(peer));
    }
}

fn speeds(peer: &Peer) -> String {
    let lines = [(peer.speed, "received"), (peer.upload_speed, "sent")];
    let lines: Vec<String> = lines
        .into_iter()
        .filter(|(speed, _)| *speed > 0)
        .map(|(speed, direction)| format!("{} {direction}", format::speed(speed)))
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_directions_with_traffic_are_named() {
        let peer = |speed, upload_speed| speeds(&Peer { speed, upload_speed, ..Peer::default() });
        assert_eq!(peer(0, 0), "");
        assert_eq!(peer(1000, 0), "1.0 kB/s received");
        assert_eq!(peer(1000, 2000), "1.0 kB/s received\n2.0 kB/s sent");
    }
}
