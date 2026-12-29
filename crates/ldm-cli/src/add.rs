//! `ldm add`, from its options to requests, and what `ldm video` and `ldm links` share with it.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use ldm_ipc::protocol::{
    Add, Empty, Get, GetSettings, Id, ReadLinks, Resume, RpcError, SetStartAt, StartAtParams, error_code,
};
use ldm_ipc::types::{
    AddRequest, Cookie, DownloadId, DownloadInfo, DownloadState, IfKnown, LinkKind, Settings,
};
use ldm_ipc::{Client, Error as IpcError};

use crate::args::{self, Identity, Placement, Text};
use crate::output::{clean, without_password};
use crate::torrent::{self, Selection, Source};
use crate::{Error, connect, explain, follow, print_json, secret, settings};

/// Far above any real header, far below what could fill the memory.
const MAX_TEXT_BYTES: u64 = 256 * 1024;
const MAX_LIST_BYTES: u64 = 16 * 1024 * 1024;
/// The engine makes no more links of a pattern.
const MAX_LINKS: usize = 10_000;
/// Behind a link that the engine reads. What still ends with this was read whole: in a text, a quote or a bar ends
/// a link, and so may a full stop.
const END: &str = "ldmend";

/// Returns whether every link was added and, if followed, completed.
pub fn add(options: args::Add) -> Result<bool, Error> {
    let mut template = AddRequest {
        connections: options.connections,
        checksum: options.checksum.clone(),
        mirrors: options.mirrors.clone(),
        files: options.files.as_ref().and_then(Selection::indexes),
        ..AddRequest::default()
    };
    put(&mut template, &options.placement, options.output.as_deref())?;
    identify(&mut template, &options.identity)?;
    let mut links = options.urls.clone();
    if let Some(list) = &options.list {
        links.extend(links_in(&read(list, MAX_LIST_BYTES)?));
        if links.is_empty() {
            return Err(Error::Failed("the list holds no links".into()));
        }
    }

    let mut client = connect()?;
    set_category(&mut client, &mut template, &options.placement)?;
    let mut videos = Vec::new();
    let mut expanded = Vec::new();
    for link in links {
        let (urls, kind) = look_at(&mut client, link, options.literal)?;
        if kind == Some(LinkKind::Media) {
            videos.extend(urls.iter().cloned());
        }
        expanded.extend(urls);
    }
    if expanded.len() > 1
        && let Some(message) = options.wants_single()
    {
        return Err(Error::Usage(message.into()));
    }

    let mut adding = Adding::new(client, &options.placement);
    for link in &expanded {
        match torrent::source(link) {
            Ok(source) => adding.add(with_source(template.clone(), source), link)?,
            Err(message) => adding.fail(link, &message),
        }
    }
    for video in &videos {
        let link = clean(&secret::mask(video));
        eprintln!("ldm: {link} looks like a page with a video. 'ldm video <link>' gets the video");
    }
    adding.finish()
}

/// The links that a pattern stands for, and what they are as far as the address tells. The engine
/// judges; what it does not know is left as it is.
fn look_at(
    client: &mut Client,
    link: String,
    is_literal: bool,
) -> Result<(Vec<String>, Option<LinkKind>), Error> {
    let has_scheme = link.contains("://");
    let is_bare = !has_scheme && link.get(..4).is_some_and(|start| start.eq_ignore_ascii_case("www."));
    let has_pattern = !is_literal && link.contains(['[', '{']);
    if torrent::is_magnet(&link) || !has_scheme && !is_bare {
        return Ok((vec![link], None));
    }
    if is_bare && is_literal {
        return Ok((vec![format!("https://{link}")], None));
    }
    let mut read = |text: String| match client.call::<ReadLinks>(ldm_ipc::protocol::Text { text }) {
        Ok(found) => Ok(found),
        // The pattern itself is no address.
        Err(IpcError::Rpc(error)) if has_pattern && error.code == error_code::INVALID => {
            Err(Error::Failed(error.message))
        }
        Err(IpcError::Rpc(_)) => Ok(Vec::new()),
        Err(error) => Err(Error::from(error)),
    };
    if !has_pattern && !is_bare {
        let kind = read(link.clone())?.first().map(|link| link.kind);
        return Ok((vec![link], kind));
    }
    let found = read(marked(&link))?;
    let kind = found.first().map(|link| link.kind);
    if found.len() >= MAX_LINKS {
        let message = format!(
            "{} stands for {MAX_LINKS} links or more. Add fewer at a time",
            clean(&secret::mask(&link))
        );
        return Err(Error::Failed(message));
    }
    let whole: Option<Vec<String>> =
        found.iter().map(|link| link.url.strip_suffix(END).map(str::to_owned)).collect();
    match whole {
        Some(links) if !links.is_empty() => Ok((links, kind)),
        // Then the brackets are no pattern, and only a text would end there.
        _ if found.len() < 2 && has_scheme => Ok((vec![link], kind)),
        _ => Err(Error::Failed(format!(
            "{} has a character with which a link ends. Write a quote as %22 and a bar as %7C, or use '--literal' \
             if its brackets are no pattern",
            clean(&secret::mask(&link))
        ))),
    }
}

/// With [`END`] behind it, in the path at the earliest. What follows a `#` is not for the server.
fn marked(link: &str) -> String {
    let link = link.split('#').next().unwrap_or_default();
    let rest = link.split_once("://").map_or(link, |(_, rest)| rest);
    format!("{link}{}{END}", if rest.contains(['/', '?']) { "" } else { "/" })
}

/// Adds downloads one by one and says how it went.
pub struct Adding<'a> {
    pub client: Client,
    placement: &'a Placement,
    added: Vec<DownloadInfo>,
    has_failed: bool,
}

impl<'a> Adding<'a> {
    pub fn new(client: Client, placement: &'a Placement) -> Self {
        Self { client, placement, added: Vec::new(), has_failed: false }
    }

    /// `link` names it in errors.
    pub fn add(&mut self, request: AddRequest, link: &str) -> Result<(), Error> {
        let if_known = if self.placement.again { IfKnown::Add } else { IfKnown::Refuse };
        let mut added = self.client.call::<Add>(AddRequest { if_known, ..request.clone() });
        if let Err(IpcError::Rpc(RpcError { code: error_code::KNOWN, data, .. })) = &added {
            added = self.add_known(data.map(|data| data.id), request, link)?;
        }
        // The hours for downloads hold for whatever is new, until somebody resumes it.
        if let Ok(info) = &added
            && self.placement.now
            && is_planned(info)
        {
            added = self.client.call::<Resume>(Id { id: info.id });
        }
        match added {
            Ok(info) => {
                if !self.placement.json {
                    writeln!(io::stdout(), "Added {}: {}{}", info.id, path_text(&info), plan_text(&info))?;
                }
                self.added.push(info);
            }
            Err(IpcError::Rpc(error)) => self.fail(link, &explain(&error)),
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    /// What is complete is loaded once more, and what is not goes on instead of coming twice.
    fn add_known(
        &mut self,
        id: Option<DownloadId>,
        request: AddRequest,
        link: &str,
    ) -> Result<Result<DownloadInfo, IpcError>, Error> {
        let link = clean(&secret::mask(link));
        let known = match id.map(|id| self.client.call::<Get>(Id { id })) {
            Some(Ok(info)) => Some(info),
            // It has gone meanwhile.
            None | Some(Err(IpcError::Rpc(_))) => None,
            Some(Err(error)) => return Err(error.into()),
        };
        let Some(info) = known.filter(|info| !info.state.has_file()) else {
            let id = id.map(|id| format!(", as {id}")).unwrap_or_default();
            eprintln!("ldm: {link}: loaded before{id}, and now once more");
            return Ok(self.client.call::<Add>(AddRequest { if_known: IfKnown::Add, ..request }));
        };
        let id = info.id;
        if matches!(info.state, DownloadState::Failed | DownloadState::Cancelled) && !self.placement.paused {
            eprintln!("ldm: {link}: in the list already, as {id}, and tried again");
            return Ok(match self.placement.start_at {
                Some(at) => self.client.call::<SetStartAt>(StartAtParams { id, start_at: Some(at) }),
                None => self.client.call::<Resume>(Id { id }),
            });
        }
        if info.state == DownloadState::Paused && !self.placement.paused {
            eprintln!(
                "ldm: {link}: in the list already, as {id}, and paused. 'ldm resume {id}' goes on with it"
            );
        } else {
            eprintln!("ldm: {link}: in the list already, as {id}. '--again' downloads it a second time");
        }
        Ok(Ok(info))
    }

    pub fn fail(&mut self, link: &str, message: &str) {
        eprintln!("ldm: {}: {}", clean(&secret::mask(link)), clean(message));
        self.has_failed = true;
    }

    /// Returns whether everything was added and, if followed, completed.
    pub fn finish(self) -> Result<bool, Error> {
        if self.placement.json {
            let added: Vec<_> = self.added.iter().cloned().map(without_password).collect();
            print_json(&mut io::stdout().lock(), &added)?;
        }
        let ids: Vec<_> = self.added.iter().map(|info| info.id).collect();
        let all_completed = !self.placement.follow || ids.is_empty() || follow::follow(self.client, &ids)?;
        Ok(!self.has_failed && all_completed)
    }
}

fn path_text(info: &DownloadInfo) -> String {
    clean(&info.path().to_string_lossy())
}

/// It waits for a time, and not only for a place.
pub fn is_planned(info: &DownloadInfo) -> bool {
    info.state == DownloadState::Queued && (info.start_at.is_some() || info.text.status != "Queued")
}

fn plan_text(info: &DownloadInfo) -> String {
    if is_planned(info) { format!(" ({})", clean(&info.text.status)) } else { String::new() }
}

pub fn with_source(request: AddRequest, source: Source) -> AddRequest {
    match source {
        Source::Link(url) => AddRequest { url, ..request },
        Source::Torrent(content) => AddRequest { torrent: Some(content), ..request },
    }
}

/// One per line. Lines that start with `#` are comments.
fn links_in(text: &str) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        if !links.iter().any(|link| link == line) {
            links.push(line.to_owned());
        }
    }
    links
}

/// Where it goes and when, all but the category, which only the engine knows.
pub fn put(request: &mut AddRequest, placement: &Placement, output: Option<&Path>) -> Result<(), Error> {
    request.folder = placement.folder.clone();
    request.priority = placement.priority;
    request.speed_limit = placement.limit;
    request.start_paused = placement.paused;
    request.start_at = placement.start_at;
    request.unpack = placement.unpack;
    let mut directory = placement.directory.clone();
    if let Some(output) = output {
        let is_directory = output.to_string_lossy().ends_with(std::path::is_separator);
        let name = output.file_name().filter(|_| !is_directory);
        let name =
            name.ok_or_else(|| Error::Usage("--output needs a file name; use --dir for a directory".into()))?;
        let name = name.to_str().ok_or_else(|| Error::Usage("the file name is not valid UTF-8".into()))?;
        request.filename = Some(name.to_owned());
        if let Some(parent) = output.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            directory = Some(directory.unwrap_or_default().join(parent));
        }
    }
    request.directory = directory.as_deref().map(absolute).transpose()?;
    Ok(())
}

pub fn set_category(
    client: &mut Client,
    request: &mut AddRequest,
    placement: &Placement,
) -> Result<(), Error> {
    if let Some(name) = &placement.category {
        let settings: Settings = client.call::<GetSettings>(Empty {})?;
        request.category = Some(settings::category(&settings, name).map_err(Error::Usage)?.id.clone());
    }
    Ok(())
}

fn identify(request: &mut AddRequest, identity: &Identity) -> Result<(), Error> {
    request.referrer = identity.referer.clone();
    request.user_agent = identity.user_agent.clone();
    for text in &identity.headers {
        for line in read(text, MAX_TEXT_BYTES)?.lines().filter(|line| !line.trim().is_empty()) {
            let (name, value) = split_header(line)?;
            // The engine sends these only where they belong, unlike an extra header.
            match name.to_ascii_lowercase().as_str() {
                "cookie" => request.cookies = Some(value),
                "referer" => request.referrer = Some(value),
                "user-agent" => request.user_agent = Some(value),
                _ => request.headers.push((name, value)),
            }
        }
    }
    if let Some(cookie) = &identity.cookie {
        request.cookies = Some(cookie_value(&read(cookie, MAX_TEXT_BYTES)?)?);
    }
    Ok(())
}

/// A request with nothing but the link and whom the server sees.
pub fn identified(url: String, identity: &Identity) -> Result<AddRequest, Error> {
    let mut request = AddRequest::new(url);
    identify(&mut request, identity)?;
    Ok(request)
}

fn split_header(line: &str) -> Result<(String, String), Error> {
    match line.split_once(':') {
        Some((name, value)) if !name.trim().is_empty() => Ok((name.trim().into(), value.trim().into())),
        // Does not repeat the text, which may be secret.
        _ => Err(Error::Usage("headers must look like 'Name: value'".into())),
    }
}

fn cookie_value(text: &str) -> Result<String, Error> {
    let text = text.trim();
    let is_header = text.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("cookie:"));
    let value = if is_header { text[7..].trim() } else { text };
    if value.is_empty() || value.contains(['\n', '\r', '\t']) {
        return Err(Error::Usage("cookies must be a single line such as 'name=value; name2=value2'".into()));
    }
    Ok(value.to_owned())
}

/// Reads a `cookies.txt`, as extensions for browsers write it.
pub fn cookies(text: &Text) -> Result<Vec<Cookie>, Error> {
    let content = read(text, MAX_LIST_BYTES)?;
    let cookies: Vec<Cookie> = content.lines().filter_map(cookie_line).collect();
    if cookies.is_empty() {
        // Does not repeat the text, which may be secret.
        let message = "this is no cookies.txt: it needs a line for each cookie, with seven columns";
        return Err(Error::Failed(message.into()));
    }
    Ok(cookies)
}

fn cookie_line(line: &str) -> Option<Cookie> {
    // This prefix marks cookies that scripts cannot read; every other `#` begins a comment.
    let line = line.strip_prefix("#HttpOnly_").unwrap_or(line);
    if line.starts_with('#') {
        return None;
    }
    let columns: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
    let [domain, for_all_below, path, secure, expires, name, value] = columns.as_slice() else { return None };
    let is_true = |text: &str| text.eq_ignore_ascii_case("true");
    let domain = domain.trim_start_matches('.');
    let has_control = |text: &str| text.contains(char::is_control);
    if domain.is_empty() || name.is_empty() || has_control(name) || has_control(value) {
        return None;
    }
    Some(Cookie {
        domain: if is_true(for_all_below) { format!(".{domain}") } else { domain.into() },
        path: (*path).into(),
        name: (*name).into(),
        value: (*value).into(),
        secure: is_true(secure),
        expires: expires.parse().ok().filter(|&time: &u64| time > 0),
    })
}

/// The first line of a file with a password.
pub fn first_line(text: &Text) -> Result<String, Error> {
    let content = read(text, MAX_TEXT_BYTES)?;
    Ok(content.lines().next().unwrap_or_default().to_owned())
}

pub fn read(text: &Text, limit: u64) -> Result<String, Error> {
    let (name, source): (String, Box<dyn Read>) = match text {
        Text::Inline(value) => return Ok(value.clone()),
        Text::Stdin => ("standard input".into(), Box::new(io::stdin())),
        Text::File(path) => {
            let name = path.display().to_string();
            let file = fs::File::open(path).map_err(|error| Error::Failed(format!("{name}: {error}")))?;
            (name, Box::new(file))
        }
    };
    let mut value = String::new();
    let size = source
        .take(limit + 1)
        .read_to_string(&mut value)
        .map_err(|error| Error::Failed(format!("{name}: {error}")))?;
    if size as u64 > limit {
        return Err(Error::Failed(format!("{name} is too large")));
    }
    Ok(value)
}

pub fn absolute(path: &Path) -> Result<PathBuf, Error> {
    if path.to_str().is_none() {
        return Err(Error::Usage("the directory name is not valid UTF-8".into()));
    }
    std::path::absolute(path).map_err(|error| Error::Failed(format!("{}: {error}", path.display())))
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    fn placed(placement: Placement, output: Option<&str>) -> Result<AddRequest, Error> {
        let mut request = AddRequest::default();
        put(&mut request, &placement, output.map(Path::new)).map(|()| request)
    }

    #[test]
    fn output_may_contain_a_directory() {
        let cwd = env::current_dir().unwrap();
        let request = placed(Placement::default(), Some("sub/a.iso")).unwrap();
        assert_eq!(request.filename.as_deref(), Some("a.iso"));
        assert_eq!(request.directory, Some(cwd.join("sub")));

        let data = Placement { directory: Some("/data".into()), ..Placement::default() };
        let request = placed(data, Some("a.iso")).unwrap();
        assert_eq!(request.directory, Some(std::path::absolute("/data").unwrap()));

        let request = placed(Placement::default(), Some("a.iso")).unwrap();
        assert_eq!(request.directory, None);
        assert!(matches!(placed(Placement::default(), Some("sub/")), Err(Error::Usage(_))));
    }

    #[test]
    fn credentials_go_to_their_own_fields() {
        let inline = |text: &str| Text::Inline(text.into());
        let identity = Identity {
            headers: vec![inline("Cookie: a=1"), inline("X-Token: b: c"), inline("user-agent: UA")],
            ..Identity::default()
        };
        let request = identified("https://e.com".into(), &identity).unwrap();
        assert_eq!(request.cookies.as_deref(), Some("a=1"));
        assert_eq!(request.user_agent.as_deref(), Some("UA"));
        assert_eq!(request.headers, [("X-Token".to_owned(), "b: c".to_owned())]);
    }

    #[test]
    fn cookies_are_one_line() {
        let value = |text| cookie_value(text).map_err(|error| error.to_string());
        assert_eq!(value("a=1; b=2\n").unwrap(), "a=1; b=2");
        assert_eq!(value("Cookie: a=1").unwrap(), "a=1");
        assert_eq!(value("é=1").unwrap(), "é=1");
        assert!(value("").is_err());
        assert!(
            value(".example.com\tTRUE\t/\tTRUE\t0\ta\tsecret").is_err_and(|error| !error.contains("secret"))
        );
    }

    #[test]
    fn cookies_of_a_browser() {
        let text = "# Netscape HTTP Cookie File\n\
                    .example.com\tTRUE\t/\tTRUE\t1893456000\tsession\ts3cret\r\n\
                    #HttpOnly_video.example\tFALSE\t/watch\tFALSE\t0\tid\t\n\nnonsense\n";
        let cookies = cookies(&Text::Inline(text.into())).unwrap();
        let [first, second] = cookies.as_slice() else { panic!("{cookies:?}") };
        assert_eq!((first.domain.as_str(), first.value.as_str()), (".example.com", "s3cret"));
        assert_eq!((first.secure, first.expires), (true, Some(1_893_456_000)));
        assert_eq!((second.domain.as_str(), second.path.as_str()), ("video.example", "/watch"));
        assert_eq!((second.secure, second.expires), (false, None));
        let wrong = super::cookies(&Text::Inline("session=s3cret".into())).unwrap_err();
        assert!(!wrong.to_string().contains("s3cret"));
    }

    #[test]
    fn malformed_headers_are_not_repeated() {
        assert!(split_header("topsecret").is_err_and(|error| !error.to_string().contains("topsecret")));
    }

    #[test]
    fn lists_hold_one_link_per_line() {
        let text = "# files\r\nhttps://e.com/a\r\n\n  my file.torrent \nhttps://e.com/a\n";
        assert_eq!(links_in(text), ["https://e.com/a", "my file.torrent"]);
    }

    #[test]
    fn the_mark_is_in_the_path_or_behind_it() {
        assert_eq!(marked("http://e.com/a[1-3].zip"), "http://e.com/a[1-3].zipldmend");
        assert_eq!(marked("http://e.com?a=[1-3]#top"), "http://e.com?a=[1-3]ldmend");
        assert_eq!(marked("http://m[1-3].e.com"), "http://m[1-3].e.com/ldmend");
        assert_eq!(marked("www.e.com/{a,b}"), "www.e.com/{a,b}ldmend");
    }
}
