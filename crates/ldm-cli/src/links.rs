//! `ldm links`: what a web page leads to.

use std::io::{self, IsTerminal, Write};
use std::time::Duration;

use ldm_ipc::protocol::{Empty, GetSettings, InspectPage, PageParams};
use ldm_ipc::types::{AddRequest, Link, LinkKind, MediaRequest, MediaSettings, PageLinks, Settings};

use crate::add::{Adding, cookies, put, set_category};
use crate::args;
use crate::look::{Ink, Line, span};
use crate::output::{clean, cut_middle, fit, width};
use crate::report::heading;
use crate::video::file_name;
use crate::{Error, connect, print_json, settings, show};

/// The engine gives up after 45 seconds.
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_NAME: usize = 48;

pub fn links(options: args::Links) -> Result<bool, Error> {
    let cookies = options.cookies.as_ref().map(cookies).transpose()?.unwrap_or_default();
    let mut client = connect()?;
    let settings = client.call::<GetSettings>(Empty {})?;
    let types = Types::parse(&options.types, &settings).map_err(Error::Usage)?;
    if io::stderr().is_terminal() {
        eprintln!("Looking at {}", clean(&options.page));
    }
    client.set_timeout(Some(TIMEOUT)).map_err(ldm_ipc::Error::from)?;
    let page =
        client.call::<InspectPage>(PageParams { url: options.page.clone(), cookies: cookies.clone() })?;
    client.set_timeout(Some(crate::CALL_TIMEOUT)).map_err(ldm_ipc::Error::from)?;

    let wanted = |number: usize, link: &Link| {
        let is_named = options.items.as_ref().is_some_and(|items| items.has(number));
        let is_right_kind = if options.items.is_some() { is_named } else { types.has(link) };
        is_right_kind && options.text.as_deref().is_none_or(|text| holds(link, text))
    };
    let found: Vec<(usize, &Link)> = page
        .links
        .iter()
        .enumerate()
        .map(|(index, link)| (index + 1, link))
        .filter(|(n, l)| wanted(*n, l))
        .collect();
    if options.adds {
        if found.is_empty() {
            return Err(Error::Failed("no link on this page fits".into()));
        }
        let mut template = AddRequest::default();
        put(&mut template, &options.placement, None)?;
        set_category(&mut client, &mut template, &options.placement)?;
        template.folder = template.folder.take().or_else(|| file_name(&page.title));
        let mut adding = Adding::new(client, &options.placement);
        for (_, link) in found {
            let mut request = request(link, &template, &options.page, &settings.media);
            if let Some(media) = &mut request.media {
                media.cookies = cookies.clone();
            }
            adding.add(request, &link.url)?;
        }
        return adding.finish();
    }

    let mut out = io::stdout().lock();
    if options.placement.json {
        let links: Vec<Link> = found.into_iter().map(|(_, link)| link.clone()).collect();
        print_json(&mut out, &PageLinks { title: page.title, links })?;
        return Ok(true);
    }
    let left_out = page.links.iter().filter(|link| link.kind == LinkKind::Page).count();
    let shows_pages =
        types.0.contains(&Type::All) || found.iter().any(|(_, link)| link.kind == LinkKind::Page);
    let lines = lines(&page.title, &found, &settings);
    show::print(lines, show::page(), &mut out)?;
    if !shows_pages && left_out > 0 && options.items.is_none() {
        let pages = if left_out == 1 { "1 link".into() } else { format!("{left_out} links") };
        writeln!(out, "{pages} to other pages left out. '--type all' shows everything")?;
    }
    Ok(true)
}

/// Pages of sites with videos are fetched as videos.
pub fn request(link: &Link, template: &AddRequest, page: &str, media: &MediaSettings) -> AddRequest {
    let is_video = link.kind == LinkKind::Media;
    let media = is_video.then(|| MediaRequest {
        format: media.format,
        max_height: media.max_height,
        subtitles: media.subtitles.clone(),
        cookies: Vec::new(),
    });
    AddRequest { url: link.url.clone(), referrer: Some(page.to_owned()), media, ..template.clone() }
}

pub fn holds(link: &Link, text: &str) -> bool {
    let text = text.to_lowercase();
    [link.url.as_str(), &link.label, link.filename.as_deref().unwrap_or_default()]
        .iter()
        .any(|part| part.to_lowercase().contains(&text))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Type {
    All,
    Page,
    Torrent,
    Video,
    /// Of no category.
    File,
    Category(String),
}

/// Without any, everything but links to other pages.
#[derive(Debug, PartialEq)]
struct Types(Vec<Type>);

impl Types {
    fn parse(names: &[String], settings: &Settings) -> Result<Self, String> {
        let mut types = Vec::new();
        for name in names {
            match name.to_ascii_lowercase().as_str() {
                "all" => types.push(Type::All),
                "page" | "pages" => types.push(Type::Page),
                "torrent" | "torrents" => types.push(Type::Torrent),
                "file" | "files" | "other" => types.push(Type::File),
                lower => {
                    let category = settings::category(settings, name);
                    if matches!(lower, "video" | "videos") {
                        types.push(Type::Video);
                    }
                    match category {
                        Ok(category) => types.push(Type::Category(category.id.clone())),
                        Err(_) if types.last() == Some(&Type::Video) => {}
                        Err(error) => return Err(format!("{error}, and torrent, file, page, all")),
                    }
                }
            }
        }
        Ok(Self(types))
    }

    fn has(&self, link: &Link) -> bool {
        if self.0.is_empty() {
            return link.kind != LinkKind::Page;
        }
        self.0.iter().any(|wanted| match wanted {
            Type::All => true,
            Type::Page => link.kind == LinkKind::Page,
            Type::Torrent => link.kind == LinkKind::Torrent,
            Type::Video => link.kind == LinkKind::Media,
            Type::File => link.kind == LinkKind::File && link.category.is_none(),
            Type::Category(id) => link.category.as_ref() == Some(id),
        })
    }
}

/// What a link is, in a word.
pub fn kind_name(link: &Link, settings: &Settings) -> String {
    let known = settings.categories.iter().find(|category| Some(&category.id) == link.category.as_ref());
    match (link.kind, known) {
        (LinkKind::Media, _) => "Video".into(),
        (LinkKind::Torrent, _) => "Torrent".into(),
        (LinkKind::Page, _) => "Page".into(),
        (LinkKind::File, Some(category)) => clean(&category.name),
        (LinkKind::File, None) => "File".into(),
    }
}

/// The name of its file, or else the end of its address.
pub fn name(link: &Link) -> String {
    let name = link.filename.as_deref().filter(|name| !name.is_empty());
    clean(name.unwrap_or_else(|| {
        let address = link.url.split_once("://").map_or(link.url.as_str(), |(_, rest)| rest);
        address.trim_end_matches('/')
    }))
}

fn lines(title: &str, found: &[(usize, &Link)], settings: &Settings) -> Vec<Line> {
    let count = if found.len() == 1 { "1 link".to_owned() } else { format!("{} links", found.len()) };
    let mut lines = match clean(title) {
        title if title.trim().is_empty() => vec![heading(&count, "")],
        title => vec![heading(&title, &count)],
    };
    let digits = found.last().map_or(0, |(number, _)| number.to_string().len()).max(2);
    let kinds: Vec<String> = found.iter().map(|(_, link)| kind_name(link, settings)).collect();
    let kind_width = kinds.iter().map(|kind| width(kind)).max().unwrap_or(0).min(16);
    let names: Vec<String> = found.iter().map(|(_, link)| cut_middle(&name(link), MAX_NAME, "…")).collect();
    let name_width = names.iter().map(|name| width(name)).max().unwrap_or(0);
    for (((number, link), kind), name) in found.iter().zip(&kinds).zip(&names) {
        let start = format!("{number:>digits$}  {}  ", fit(kind, kind_width));
        let label = clean(link.label.trim());
        let label = if label == *name { String::new() } else { format!("  {label}") };
        let name = if label.is_empty() { name.clone() } else { fit(name, name_width) };
        lines.push(vec![span(start, Ink::Faint), span(name, Ink::Plain), span(label, Ink::Faint)]);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str, kind: LinkKind, category: Option<&str>) -> Link {
        let filename = (kind == LinkKind::File).then(|| url.rsplit('/').next().unwrap().to_owned());
        Link {
            url: url.into(),
            kind,
            filename,
            category: category.map(str::to_owned),
            label: "Get it".into(),
        }
    }

    fn page() -> Vec<Link> {
        vec![
            link("https://e.com/a.mp4", LinkKind::File, Some("video")),
            link("https://youtu.be/x", LinkKind::Media, None),
            link("https://e.com/a.pdf", LinkKind::File, Some("document")),
            link("https://e.com/a.bin", LinkKind::File, None),
            link("magnet:?xt=1", LinkKind::Torrent, None),
            link("https://e.com/about", LinkKind::Page, None),
        ]
    }

    #[test]
    fn types_are_categories_and_kinds() {
        let settings = Settings::default();
        let found = |names: &str| -> Result<Vec<usize>, String> {
            let names: Vec<String> =
                names.split(',').filter(|name| !name.is_empty()).map(str::to_owned).collect();
            let types = Types::parse(&names, &settings)?;
            Ok(page()
                .iter()
                .enumerate()
                .filter(|(_, link)| types.has(link))
                .map(|(index, _)| index)
                .collect())
        };
        assert_eq!(found(""), Ok(vec![0, 1, 2, 3, 4]));
        assert_eq!(found("video"), Ok(vec![0, 1]));
        assert_eq!(found("Documents,torrent"), Ok(vec![2, 4]));
        assert_eq!(found("file"), Ok(vec![3]));
        assert_eq!(found("page"), Ok(vec![5]));
        assert_eq!(found("all").unwrap().len(), 6);
        assert!(found("films").unwrap_err().contains("video, music"));
    }

    #[test]
    fn videos_are_fetched_as_videos() {
        let media = MediaSettings { max_height: Some(720), ..MediaSettings::default() };
        let template = AddRequest { folder: Some("Talks".into()), ..AddRequest::default() };
        let requests: Vec<AddRequest> =
            page().iter().map(|link| request(link, &template, "https://e.com/list", &media)).collect();
        assert_eq!(requests[1].media.as_ref().unwrap().max_height, Some(720));
        assert!(requests[0].media.is_none());
        assert!(requests.iter().all(|request| request.folder.as_deref() == Some("Talks")));
        assert_eq!(requests[2].referrer.as_deref(), Some("https://e.com/list"));
    }

    #[test]
    fn the_list_is_legible() {
        let links = page();
        let found: Vec<(usize, &Link)> =
            links.iter().enumerate().map(|(index, link)| (index + 1, link)).collect();
        let text = |line: &Line| line.iter().map(|span| span.text.as_str()).collect::<String>();
        let lines = lines("My\u{1b}[2J page", &found[..2], &Settings::default());
        assert_eq!(text(&lines[0]), "My\u{fffd}[2J page  2 links");
        assert_eq!(text(&lines[1]), " 1  Videos  a.mp4       Get it");
        assert_eq!(text(&lines[2]), " 2  Video   youtu.be/x  Get it");
        assert!(holds(&links[0], "GET") && holds(&links[2], "PDF") && !holds(&links[2], "mp4"));
    }
}
