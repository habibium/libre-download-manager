//! Many links at once, from a page or a selection.

use ldm_ipc::protocol::{Add, Empty, GetSettings, ReadLinks, Text};
use ldm_ipc::types::{AddRequest, Cookie, IfKnown, MediaSettings};
use serde::Deserialize;
use serde_json::{Value, json};

use super::answer::{Answer, Problem, Response};
use super::videos::Format;
use super::{connect, file_address, has_scheme, not_empty};

/// Leaves room below what browsers accept.
const LONGEST_LIST: usize = 900_000;
const MOST_LINKS: usize = 1_000;

pub fn read(text: String) -> Answer {
    let mut client = connect()?;
    let links = client.call::<ReadLinks>(Text { text })?;
    let categories = client.call::<GetSettings>(Empty {})?.categories;
    let mut room = LONGEST_LIST;
    let links = links.iter().map(|link| {
        json!({"url": link.url, "kind": link.kind, "filename": link.filename, "category": link.category})
    });
    let links: Vec<Value> = links
        .take_while(|link| {
            let length = link.to_string().len() + 1;
            let fits = length <= room;
            room = room.saturating_sub(length);
            fits
        })
        .collect();
    let categories = categories.iter().map(|category| json!({"id": category.id, "name": category.name}));
    Ok(Response::with(json!({"links": links, "categories": categories.collect::<Vec<_>>()})))
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Links {
    links: Vec<Link>,
    /// Name of a folder below the download folder. The engine makes it harmless.
    folder: Option<String>,
    user_agent: Option<String>,
    /// Of the videos among them.
    #[serde(default)]
    format: Format,
    height: Option<u32>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    url: String,
    /// As the browser would send it, so it depends on the address.
    referrer: Option<String>,
    /// Value of the header, for a file.
    cookies: Option<String>,
    /// The address is that of a page with a video, whose cookies these are.
    video: Option<Vec<Cookie>>,
}

impl Links {
    pub fn add(mut self) -> Answer {
        if self.links.len() > MOST_LINKS {
            return Err("these are too many links at once".into());
        }
        let mut client = connect()?;
        let settings = client.call::<GetSettings>(Empty {})?.media;
        let (mut added, mut known, mut failed, mut problem) = (0, 0, 0, None);
        for link in std::mem::take(&mut self.links) {
            let result = self
                .request(link, &settings)
                .and_then(|request| client.call::<Add>(request).map_err(Problem::from));
            match result {
                Ok(_) => added += 1,
                Err(error) if error.code == Some("known") => known += 1,
                Err(error) if error.is_final => return Err(error),
                Err(error) => {
                    failed += 1;
                    problem.get_or_insert(error);
                }
            }
        }
        let counts = json!({"added": added, "known": known, "failed": failed});
        Ok(Response::with(counts).noting(problem))
    }

    fn request(&self, link: Link, settings: &MediaSettings) -> Result<AddRequest, Problem> {
        let common = AddRequest {
            folder: not_empty(self.folder.clone()),
            if_known: IfKnown::Refuse,
            ..AddRequest::default()
        };
        if has_scheme(&link.url, "magnet:?") {
            return Ok(AddRequest { url: link.url, ..common });
        }
        let common =
            AddRequest { url: file_address(link.url)?, referrer: not_empty(link.referrer), ..common };
        Ok(match link.video {
            Some(cookies) => {
                AddRequest { media: Some(self.format.request(self.height, cookies, settings)), ..common }
            }
            None => AddRequest {
                cookies: not_empty(link.cookies),
                user_agent: not_empty(self.user_agent.clone()),
                ..common
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Request;
    use super::super::tests::parse;
    use super::*;

    #[test]
    fn links_share_a_folder_but_not_cookies() {
        let Some(Request::AddLinks(mut links)) = parse(
            r#"{"type":"add-links","folder":"Course","userAgent":"UA","links":[
                {"url":"https://e.com/a.pdf","cookies":"a=1","referrer":"https://e.com/"},
                {"url":"https://e.com/watch","video":[{"name":"b"}]},
                {"url":"magnet:?xt=1","cookies":"a=1","referrer":"https://e.com/"},
                {"url":"ftp://e.com/a.iso"},
                {"url":"file:///etc/passwd"}]}"#,
        ) else {
            panic!("not parsed")
        };
        let all = std::mem::take(&mut links.links);
        let settings = MediaSettings::default();
        let requests: Vec<_> = all.into_iter().map(|link| links.request(link, &settings)).collect();
        let [Ok(file), Ok(video), Ok(magnet), Ok(ftp), Err(_)] = &requests[..] else {
            panic!("{requests:?}")
        };
        assert_eq!(
            file,
            &AddRequest {
                folder: Some("Course".into()),
                referrer: Some("https://e.com/".into()),
                user_agent: Some("UA".into()),
                cookies: Some("a=1".into()),
                if_known: IfKnown::Refuse,
                ..AddRequest::new("https://e.com/a.pdf")
            }
        );
        assert_eq!(video.cookies, None);
        assert_eq!(video.media.as_ref().unwrap().cookies[0].name, "b");
        assert_eq!((&magnet.cookies, &magnet.referrer), (&None, &None));
        assert_eq!(magnet.folder.as_deref(), Some("Course"));
        assert_eq!(ftp.url, "ftp://e.com/a.iso");
    }
}
