//! Offers a link that somebody has copied elsewhere, once. Only looks when the window gets the focus.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::protocol::{ReadLinks, Text};
use ldm_ipc::types::{Link, LinkKind};

use super::Window;
use super::messages::Connection;
use crate::links::{self, Offer};

/// Longer texts are no links that somebody wants to load now.
const LONGEST: usize = 20_000;
/// Password managers mark with this what nobody else should look at.
const SECRET: &str = "x-kde-passwordManagerHint";

/// "Download “ubuntu.iso”?"
fn question(links: &[&Link]) -> Option<String> {
    let [link] = links else {
        return (!links.is_empty()).then(|| format!("Download {} copied links?", links.len()));
    };
    let from = links::host(&link.url).unwrap_or_default();
    let name = link.filename.clone().filter(|name| !name.is_empty());
    Some(match (link.kind, name) {
        (LinkKind::Media, _) => format!("Download the video from {from}?"),
        (LinkKind::Torrent, name) => match name.or_else(|| links::magnet_name(&link.url)) {
            Some(name) => format!("Download “{name}”?"),
            None => "Download the copied torrent?".into(),
        },
        (_, Some(name)) => format!("Download “{name}”?"),
        (_, None) => format!("Download the copied link from {from}?"),
    })
}

fn fingerprint(text: &str) -> String {
    glib::compute_checksum_for_string(glib::ChecksumType::Sha256, text.trim())
        .map(Into::into)
        .unwrap_or_default()
}

impl Window {
    pub(super) fn build_clipboard_bar(&self) -> gtk::Widget {
        let add = gtk::Button::builder().label("_Download…").use_underline(true).build();
        add.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                let links = window.imp().copied.take();
                window.show_copied();
                window.open_add_dialog(Offer::from(links));
            }
        ));
        let close = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text("Dismiss").build();
        close.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.imp().copied.take();
                window.show_copied();
            }
        ));
        self.hint_bar("edit-paste-symbolic", &self.imp().clipboard_text, &add, &close)
    }

    pub(super) fn show_copied(&self) {
        let bar = self.imp().clipboard_bar.get().expect("set by build()");
        bar.set_visible(!self.imp().copied.borrow().is_empty());
        self.show_browser_hint(!self.visible_infos().is_empty());
    }

    pub(super) fn look_at_clipboard(&self) {
        let clipboard = self.clipboard();
        // What this app has copied itself is no news.
        if !self.is_active()
            || clipboard.is_local()
            || clipboard.formats().contain_mime_type(SECRET)
            || self.visible_dialog().is_some()
            || self.imp().connection.get() != Connection::Connected
            || !self.memory().offers_clipboard()
        {
            return;
        }
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Ok(Some(text)) = clipboard.read_text_future().await else { return };
                if text.len() <= LONGEST {
                    window.offer_copied(&text).await;
                }
            }
        ));
    }

    async fn offer_copied(&self, text: &str) {
        let print = fingerprint(text);
        if self.memory().last_offer().as_deref() == Some(&print) {
            return;
        }
        self.imp().copied.take();
        self.show_copied();
        if links::only_links(text).is_none() {
            return;
        }
        let engine = self.engine().clone();
        let Ok(found) = engine.ask::<ReadLinks>(Text { text: text.into() }).await else { return };
        let is_known = |link: &Link| self.visible_infos().iter().any(|info| info.url == link.url);
        let wanted: Vec<&Link> =
            found.iter().filter(|link| link.kind != LinkKind::Page && !is_known(link)).collect();
        // Somebody may have opened a dialog meanwhile.
        let Some(question) = question(&wanted).filter(|_| self.visible_dialog().is_none()) else { return };
        self.memory().set_last_offer(&print);
        self.imp().clipboard_text.set_text(&question);
        self.imp().copied.replace(links::lines(text));
        self.show_copied();
    }

    /// This text need not be offered any more, because somebody has seen it already.
    pub fn has_offered(&self, text: &str) {
        self.memory().set_last_offer(&fingerprint(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_what_was_copied() {
        let link = |url: &str, kind, filename: Option<&str>| Link {
            url: url.into(),
            kind,
            filename: filename.map(Into::into),
            ..Link::default()
        };
        let file = link("https://a.test/x.iso", LinkKind::File, Some("x.iso"));
        let video = link("https://www.youtube.com/watch?v=1", LinkKind::Media, None);
        let magnet = link("magnet:?xt=urn:btih:abc&dn=Big+Buck", LinkKind::Torrent, None);
        assert_eq!(question(&[&file]).unwrap(), "Download “x.iso”?");
        assert_eq!(question(&[&video]).unwrap(), "Download the video from youtube.com?");
        assert_eq!(question(&[&magnet]).unwrap(), "Download “Big Buck”?");
        assert_eq!(question(&[&file, &video]).unwrap(), "Download 2 copied links?");
        assert_eq!(question(&[]), None);
    }

    #[test]
    fn a_fingerprint_does_not_tell_the_text() {
        let print = fingerprint("https://a.test/secret\n");
        assert_eq!(print, fingerprint("https://a.test/secret"));
        assert!(print.len() == 64 && !print.contains("secret"));
    }
}
