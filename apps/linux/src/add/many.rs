//! Many links at once: how many there are, with a way to look at them.

use std::rc::Rc;

use adw::prelude::*;
use ldm_ipc::types::{Category, Link, LinkKind, MediaRequest, MediaSettings};

use crate::category::{link_groups, link_icon};
use crate::checklist::{CheckList, Entry};
use crate::links::without_password;
use crate::video::QualityRows;

const TALLEST: i32 = 300;

pub struct Many {
    pub root: adw::PreferencesGroup,
    row: adw::ExpanderRow,
    list: CheckList,
    quality: Rc<QualityRows>,
}

impl Many {
    pub fn new(changed: impl Fn() + 'static) -> Self {
        let list = CheckList::new("Links", ("link", "links"), Some(TALLEST));
        let row = adw::ExpanderRow::builder().use_markup(false).build();
        row.add_row(&list);
        let quality = QualityRows::new("Videos As");
        let root = adw::PreferencesGroup::builder().visible(false).build();
        root.add(&row);
        root.add(&quality.quality);
        root.add(&quality.plays_everywhere);
        list.connect_chosen(move |_| changed());
        Self { root, row, list, quality }
    }

    pub fn show(&self, links: &[&Link], categories: &[Category], settings: &MediaSettings) {
        self.root.set_visible(!links.is_empty());
        let links: Vec<Link> = links.iter().map(|&link| link.clone()).collect();
        self.row.set_title(&match links.len() {
            1 => "1 link".to_owned(),
            count => format!("{count} links"),
        });
        let groups = link_groups(&links, categories);
        let groups: Vec<String> = groups.iter().map(|(name, count)| format!("{name}: {count}")).collect();
        self.row.set_subtitle(&groups.join(" · "));
        self.list.set(links.iter().map(entry).collect(), |_| true);
        let has_videos = links.iter().any(|link| link.kind == LinkKind::Media);
        self.quality.quality.set_visible(has_videos);
        self.quality.plays_everywhere.set_visible(has_videos);
        self.quality.show_usual(settings);
    }

    /// Positions of those that are wanted.
    pub fn chosen(&self) -> Vec<usize> {
        self.list.chosen()
    }

    pub fn media(&self, settings: &MediaSettings) -> MediaRequest {
        MediaRequest { subtitles: settings.subtitles.clone(), ..self.quality.request() }
    }
}

pub fn entry(link: &Link) -> Entry {
    let address = without_password(&link.url);
    let name = link.filename.clone().filter(|name| !name.is_empty());
    let has_name = name.is_some();
    let title = name.or_else(|| Some(link.label.clone()).filter(|label| !label.is_empty()));
    let is_label_news = has_name && !link.label.is_empty() && Some(&link.label) != title.as_ref();
    let subtitle = match (&title, is_label_news) {
        (None, _) => String::new(),
        (Some(_), true) => format!("{} · {address}", link.label),
        (Some(_), false) => address.clone(),
    };
    Entry { title: title.unwrap_or(address), subtitle, icon: link_icon(link), ..Entry::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_called_what_is_known_of_it() {
        let link = |filename: Option<&str>, label: &str| {
            let entry = entry(&Link {
                url: "https://a.test/x".into(),
                filename: filename.map(Into::into),
                label: label.into(),
                ..Link::default()
            });
            (entry.title, entry.subtitle)
        };
        let both = |title: &str, subtitle: &str| (title.to_owned(), subtitle.to_owned());
        assert_eq!(link(Some("x.pdf"), "Handbook"), both("x.pdf", "Handbook · https://a.test/x"));
        assert_eq!(link(Some("x.pdf"), "x.pdf"), both("x.pdf", "https://a.test/x"));
        assert_eq!(link(None, "About us"), both("About us", "https://a.test/x"));
        assert_eq!(link(None, ""), both("https://a.test/x", ""));
        let private = Link { url: "ftp://ada:secret@a.test/x".into(), ..Link::default() };
        assert_eq!(entry(&private).title, "ftp://ada:•••@a.test/x");
    }
}
