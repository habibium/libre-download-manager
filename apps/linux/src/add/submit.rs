//! Hands everything in the dialog to the engine, and keeps what it does not accept.

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::glib;
use ldm_ipc::types::{AddRequest, DownloadId};

use super::AddDialog;
use super::torrent::Source;
use crate::links::is_web_link;
use crate::menus::PRIORITIES;
use crate::{checksum, links};

/// Something that is about to be added, and how to name it if that fails.
struct Item {
    name: String,
    /// `None` for a line of text.
    torrent: Option<Source>,
    request: AddRequest,
}

impl AddDialog {
    /// Options for all of them. An error says which one is wrong.
    fn options(&self) -> Result<AddRequest, String> {
        let imp = self.imp();
        let connections = imp.connections.get().unwrap().value() as u32;
        let mut options = AddRequest {
            directory: imp.folder.borrow().clone(),
            connections: Some(connections)
                .filter(|&connections| connections != imp.default_connections.get()),
            speed_limit: imp.speed.get().unwrap().get(),
            priority: PRIORITIES.get(imp.priority.selected() as usize).copied().unwrap_or_default(),
            start_paused: imp.paused.is_active(),
            ..AddRequest::default()
        };
        if self.single_link().is_some() {
            options.filename = Some(imp.name.text().trim().to_owned()).filter(|name| !name.is_empty());
            options.checksum = checksum::read(&imp.checksum.text())
                .map_err(|problem| format!("The checksum is not complete: {problem}"))?
                .map(|checksum| checksum.value);
            options.mirrors = read_mirrors(&imp.mirrors.text())?;
        }
        Ok(options)
    }

    fn items(&self, options: &AddRequest) -> Vec<Item> {
        let with_options = |request: AddRequest| AddRequest {
            url: request.url,
            torrent: request.torrent,
            files: request.files,
            ..options.clone()
        };
        let torrents = self.imp().torrents.borrow();
        let known = |link: &str| {
            torrents
                .iter()
                .find(|torrent| matches!(&torrent.source, Source::Magnet(magnet) if magnet == link))
        };
        let links = links::lines(&self.text()).into_iter().map(|link| {
            let request = known(&link).map_or_else(|| AddRequest::new(link.as_str()), |it| it.request());
            Item { name: link, torrent: None, request: with_options(request) }
        });
        let files = torrents.iter().filter(|torrent| matches!(torrent.source, Source::File(_)));
        let files = files.map(|torrent| Item {
            name: torrent.name(),
            torrent: Some(torrent.source.clone()),
            request: with_options(torrent.request()),
        });
        links.chain(files).collect()
    }

    pub(super) fn submit(&self) {
        let imp = self.imp();
        if imp.busy.get() || !imp.add_button.is_sensitive() {
            return;
        }
        imp.connections.get().unwrap().update();
        imp.speed.get().unwrap().commit();
        imp.error.set_visible(false);
        let options = match self.options() {
            Ok(options) => options,
            Err(message) => {
                imp.options.set_expanded(true);
                return self.show_error(&message);
            }
        };
        let items = self.items(&options);
        let total = items.len();
        // A text field that is switched off with the focus in it does not notice, and GTK warns.
        self.set_focus(gtk::Widget::NONE);
        self.set_busy(true);

        let engine = imp.engine.get().unwrap().clone();
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = dialog)]
            self,
            async move {
                let mut failures = Vec::new();
                let mut newest = None;
                for Item { name, torrent, request } in items {
                    if dialog.imp().closed.get() {
                        break;
                    }
                    match engine.add(request).await {
                        Ok(info) => {
                            newest = Some(info.id);
                            if let Some(window) = dialog.imp().window.upgrade() {
                                window.added(info.id);
                            }
                            if let Some(source) = torrent {
                                dialog.forget_torrent(&source);
                            }
                        }
                        Err(problem) => failures.push(Failure { name, is_link: torrent.is_none(), message: problem.message }),
                    }
                }
                dialog.finished(total, newest, &failures);
            }
        ));
    }

    fn finished(&self, total: usize, newest: Option<DownloadId>, failures: &[Failure]) {
        let imp = self.imp();
        let window = imp.window.upgrade();
        if let (Some(window), Some(id)) = (&window, newest) {
            window.reveal(id);
        }
        if failures.is_empty() {
            self.force_close();
            return;
        }
        if imp.closed.get() {
            if let Some(window) = window {
                window.show_message(&failures[0].message);
            }
            return;
        }
        self.set_busy(false);
        if failures.len() < total {
            let left = failures.iter().filter(|failure| failure.is_link);
            let left: Vec<&str> = left.map(|failure| failure.name.as_str()).collect();
            imp.links.buffer().set_text(&left.join("\n"));
        }
        self.refresh();
        self.show_error(&describe_failures(total, failures));
        imp.links.grab_focus();
    }
}

struct Failure {
    name: String,
    /// It has a line in the text.
    is_link: bool,
    message: String,
}

pub(super) fn read_mirrors(text: &str) -> Result<Vec<String>, String> {
    let mirrors: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    match mirrors.iter().find(|mirror| !is_web_link(mirror)) {
        Some(wrong) => Err(format!("“{wrong}” is not a web link, so it cannot be a mirror")),
        None => Ok(mirrors),
    }
}

/// Names the links only if there is more than one it could be about.
fn describe_failures(total: usize, failures: &[Failure]) -> String {
    const SHOWN: usize = 3;
    if total == 1 {
        return failures[0].message.clone();
    }
    let mut lines = vec![format!("{} of {total} downloads could not be added:", failures.len())];
    lines.extend(failures.iter().take(SHOWN).map(|failure| format!("{}: {}", failure.name, failure.message)));
    if failures.len() > SHOWN {
        lines.push(format!("… and {} more", failures.len() - SHOWN));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failures(count: usize) -> Vec<Failure> {
        let failure = |n| Failure {
            name: format!("ftp://a.test/{n}"),
            is_link: true,
            message: "Unsupported address".into(),
        };
        (1..=count).map(failure).collect()
    }

    #[test]
    fn mirrors_are_web_links() {
        assert_eq!(read_mirrors(" https://a.test/x\nhttp://b.test/x ").unwrap().len(), 2);
        assert!(read_mirrors("").unwrap().is_empty());
        assert!(read_mirrors("https://a.test/x ftp://b.test/x").unwrap_err().contains("ftp://b.test/x"));
    }

    #[test]
    fn a_single_failure_needs_no_link() {
        assert_eq!(describe_failures(1, &failures(1)), "Unsupported address");
    }

    #[test]
    fn several_failures_are_listed_but_not_endlessly() {
        assert_eq!(
            describe_failures(4, &failures(1)),
            "1 of 4 downloads could not be added:\nftp://a.test/1: Unsupported address"
        );
        let text = describe_failures(9, &failures(5));
        assert_eq!(text.lines().count(), 5);
        assert!(text.ends_with("… and 2 more"));
    }
}
