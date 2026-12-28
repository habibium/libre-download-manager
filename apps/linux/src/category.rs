//! Symbols and names for kinds of files.

use ldm_ipc::types::{Category, Link, LinkKind};

/// Clients have symbols for the categories that exist from the start.
pub fn icon(id: &str) -> &'static str {
    match id {
        "video" => "video-x-generic-symbolic",
        "music" => "audio-x-generic-symbolic",
        "picture" => "image-x-generic-symbolic",
        "document" => "x-office-document-symbolic",
        "program" => "application-x-executable-symbolic",
        "archive" => "package-x-generic-symbolic",
        _ => "text-x-generic-symbolic",
    }
}

pub fn link_icon(link: &Link) -> &'static str {
    match link.kind {
        LinkKind::Media => icon("video"),
        LinkKind::Torrent => "folder-download-symbolic",
        LinkKind::Page => "web-browser-symbolic",
        LinkKind::File => icon(link.category.as_deref().unwrap_or_default()),
    }
}

/// What kind of link it is, for a list of many.
pub fn link_group(link: &Link, categories: &[Category]) -> String {
    match link.kind {
        LinkKind::Media => "Video pages".into(),
        LinkKind::Torrent => "Torrents".into(),
        LinkKind::Page => "Web pages".into(),
        LinkKind::File => link
            .category
            .as_ref()
            .and_then(|id| categories.iter().find(|category| category.id == *id))
            .map_or_else(|| "Other files".into(), |category| category.name.clone()),
    }
}

/// The groups of `links` with the number of links in each, in the order of the categories.
pub fn link_groups(links: &[Link], categories: &[Category]) -> Vec<(String, usize)> {
    let order = categories.iter().map(|category| category.name.clone());
    let rest = ["Other files", "Video pages", "Torrents", "Web pages"].map(str::to_owned);
    let mut groups: Vec<(String, usize)> = Vec::new();
    for name in order.chain(rest) {
        if !groups.iter().any(|(known, _)| *known == name) {
            groups.push((name, 0));
        }
    }
    for link in links {
        let group = link_group(link, categories);
        if let Some((_, count)) = groups.iter_mut().find(|(name, _)| *name == group) {
            *count += 1;
        }
    }
    groups.retain(|(_, count)| *count > 0);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_counted_by_what_they_are() {
        let link = |kind, category: Option<&str>| Link {
            kind,
            category: category.map(Into::into),
            ..Link::default()
        };
        let links = [
            link(LinkKind::Page, None),
            link(LinkKind::File, Some("archive")),
            link(LinkKind::File, Some("video")),
            link(LinkKind::File, Some("gone")),
            link(LinkKind::Media, None),
            link(LinkKind::File, Some("archive")),
        ];
        let groups = link_groups(&links, &Category::defaults());
        let groups: Vec<(&str, usize)> = groups.iter().map(|(name, count)| (name.as_str(), *count)).collect();
        assert_eq!(
            groups,
            [("Videos", 1), ("Archives", 2), ("Other files", 1), ("Video pages", 1), ("Web pages", 1)]
        );
    }
}
