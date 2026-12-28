//! What the links in the text are, as the engine says.

use ldm_ipc::types::{Link, LinkKind};

use crate::links::{self, is_magnet};

/// Looking into more torrents than this at once would keep the network busy for minutes.
const FEW_TORRENTS: usize = 8;

#[derive(Debug, Default)]
pub struct Reading {
    /// The text that this is about. `None` before the first one.
    pub text: Option<String>,
    pub links: Vec<Link>,
    /// Lines without any link in them.
    pub left_out: usize,
}

impl Reading {
    pub fn new(text: String, found: Vec<Link>) -> Self {
        let lines = links::lines(&text);
        if found.is_empty() {
            // The engine decides about each of them when it is added, and says why it does not want it.
            let links = lines.into_iter().map(|line| Link {
                kind: if is_magnet(&line) { LinkKind::Torrent } else { LinkKind::File },
                url: line,
                ..Link::default()
            });
            return Self { links: links.collect(), text: Some(text), left_out: 0 };
        }
        let left_out = lines.iter().filter(|line| !may_hold_link(line)).count();
        Self { text: Some(text), links: found, left_out }
    }

    /// Torrents whose files can be shown before they are added.
    pub fn torrents(&self) -> Vec<&Link> {
        let torrents: Vec<&Link> = self.links.iter().filter(|link| link.kind == LinkKind::Torrent).collect();
        if torrents.len() > FEW_TORRENTS { Vec::new() } else { torrents }
    }

    /// Everything else.
    pub fn others(&self) -> Vec<&Link> {
        let shows_torrents = !self.torrents().is_empty();
        self.links.iter().filter(|link| !shows_torrents || link.kind != LinkKind::Torrent).collect()
    }

    /// The only link if it is not a torrent.
    pub fn single(&self) -> Option<&Link> {
        match self.links.as_slice() {
            [link] if link.kind != LinkKind::Torrent => Some(link),
            _ => None,
        }
    }
}

fn may_hold_link(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    ["://", ":\\/\\/", "magnet:", "www."].iter().any(|sign| line.contains(sign))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str, kind: LinkKind) -> Link {
        Link { url: url.into(), kind, ..Link::default() }
    }

    #[test]
    fn without_an_answer_every_line_counts() {
        let reading = Reading::new("a.test/x\n\nmagnet:?xt=urn:btih:abc".into(), Vec::new());
        assert_eq!(reading.links.len(), 2);
        assert_eq!(reading.links[0].kind, LinkKind::File);
        assert_eq!(reading.torrents().len(), 1);
        assert_eq!(reading.single(), None);
    }

    #[test]
    fn prose_between_links_is_left_out() {
        let found = vec![link("https://a.test/1", LinkKind::File), link("https://b.test/2", LinkKind::File)];
        let text = "Here they are:\nhttps://a.test/1\nhttps://b.test/2 and thanks";
        let reading = Reading::new(text.into(), found);
        assert_eq!((reading.left_out, reading.others().len()), (1, 2));
    }

    #[test]
    fn many_torrents_are_only_listed() {
        let torrents = |count| {
            let found = (0..count).map(|n| link(&format!("magnet:?{n}"), LinkKind::Torrent)).collect();
            Reading::new("magnet:".into(), found)
        };
        assert_eq!((torrents(8).torrents().len(), torrents(8).others().len()), (8, 0));
        assert_eq!((torrents(9).torrents().len(), torrents(9).others().len()), (0, 9));
    }
}
