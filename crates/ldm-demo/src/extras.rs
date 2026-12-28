//! Videos, links, plans and logins of the pretended engine.

use ldm_ipc::protocol::{
    AwaitLinkParams, Host, LoginParams, MoveParams, PageParams, RelocateParams, RenewParams, StartAtParams,
    Text, WhenDoneParams, error_code,
};
use ldm_ipc::types::{
    Category, EngineStatus, Link, LinkKind, Login, MediaDetails, MediaEntry, MediaPreview, MediaQuality,
    MediaTool, MediaTools, PageLinks, QueueMove, Subtitle, ToolOrigin, WhenDone,
};
use serde_json::{Value, json};

use crate::{Answer, DownloadState, Item, Kind, MB, Priority, World, now, read};

/// Known to have videos; everything else is judged by its ending.
const VIDEO_SITES: [&str; 4] =
    ["youtube.com/watch", "youtube.com/playlist", "youtu.be/", "video.example.org/"];

pub struct Extras {
    pub status: EngineStatus,
    /// Of the last request that was refused for it.
    pub known: Option<u64>,
    logins: Vec<Login>,
    /// Since when they are being fetched, in ticks. `None` if they are there.
    tools_since: Option<u64>,
    has_tools: bool,
}

impl Extras {
    pub fn new(has_tools: bool) -> Self {
        let login = |host: &str| Login { host: host.into(), username: "sample".into() };
        Self {
            status: EngineStatus::default(),
            known: None,
            logins: vec![login("files.example.org"), login("ftp.example.net")],
            tools_since: None,
            has_tools,
        }
    }

    fn tools(&mut self, ticks: u64) -> MediaTools {
        let progress = self.tools_since.map(|since| (ticks - since) as f64 / 24.0);
        if progress.is_some_and(|progress| progress >= 1.0) {
            (self.tools_since, self.has_tools) = (None, true);
        }
        let tool = |name: &str, purpose: &str, is_required, version: &str| MediaTool {
            name: name.into(),
            purpose: purpose.into(),
            is_required,
            origin: if self.has_tools { ToolOrigin::Own } else { ToolOrigin::Missing },
            version: self.has_tools.then(|| version.into()),
            ..MediaTool::default()
        };
        MediaTools {
            is_supported: true,
            is_ready: self.has_tools,
            tools: vec![
                tool("yt-dlp", "finds and fetches the videos", true, "2026.12.12"),
                tool("FFmpeg", "joins picture and sound", true, "8.0.1"),
                tool("QuickJS", "needed by YouTube", false, "0.12.1"),
            ],
            download_size: if self.has_tools { 0 } else { 72 * MB },
            progress: progress.filter(|progress| *progress < 1.0),
            error: None,
        }
    }
}

fn link(url: &str) -> Link {
    let name = url.split(['?', '#']).next().unwrap_or_default().rsplit('/').next().unwrap_or_default();
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_ascii_lowercase());
    let category = Category::defaults().into_iter().find(|category| category.holds(name));
    let kind = if url.starts_with("magnet:") || name.ends_with(".torrent") {
        LinkKind::Torrent
    } else if VIDEO_SITES.iter().any(|site| url.contains(site)) {
        LinkKind::Media
    } else if extension.is_none() || name.ends_with(".html") {
        LinkKind::Page
    } else {
        LinkKind::File
    };
    Link {
        url: url.into(),
        kind,
        filename: (kind == LinkKind::File).then(|| name.into()),
        category: category.map(|category| category.id),
        label: String::new(),
    }
}

/// The real engine knows more patterns; this one is enough to see a list.
fn expand(url: &str) -> Vec<String> {
    let range = url.split_once('[').and_then(|(start, rest)| {
        let (range, end) = rest.split_once(']')?;
        let (from, to) = range.split_once('-')?;
        Some((start, from.parse::<u32>().ok()?, to.parse::<u32>().ok()?, from.len(), end))
    });
    match range {
        Some((start, from, to, width, end)) if to.saturating_sub(from) < 1000 => {
            (from..=to).map(|number| format!("{start}{number:0width$}{end}")).collect()
        }
        _ => vec![url.to_owned()],
    }
}

fn video() -> MediaPreview {
    let quality = |height, fps, size| MediaQuality { height, fps, is_hdr: height > 1440, size: Some(size) };
    let subtitle = |language: &str, name: &str, is_automatic| Subtitle {
        language: language.into(),
        name: name.into(),
        is_automatic,
    };
    MediaPreview {
        url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ".into(),
        title: "Big Buck Bunny 60fps 4K – official short film".into(),
        author: "Blender".into(),
        site: "YouTube".into(),
        duration: Some(635),
        // A drawing, so that it belongs to nobody.
        thumbnail: Some(include_str!("picture.b64").trim().into()),
        qualities: vec![
            quality(2160, 60, 1_270 * MB),
            quality(1440, 60, 640 * MB),
            quality(1080, 60, 310 * MB),
            quality(720, 60, 170 * MB),
            quality(480, 30, 62 * MB),
            quality(360, 30, 34 * MB),
        ],
        audio_size: Some(10 * MB),
        subtitles: vec![
            subtitle("en", "English", false),
            subtitle("bn", "Bangla", false),
            subtitle("de", "German", true),
        ],
        ..MediaPreview::default()
    }
}

fn playlist() -> MediaPreview {
    let entry = |number: u64| MediaEntry {
        url: format!("https://www.youtube.com/watch?v=demo{number:03}"),
        title: format!("Lecture {number}: {}", ["Parsing", "Types", "Optimisation"][number as usize % 3]),
        duration: Some(2_400 + number * 97 % 900),
    };
    MediaPreview {
        url: "https://www.youtube.com/playlist?list=demo".into(),
        title: "Compilers, autumn 2026".into(),
        author: "Example University".into(),
        site: "YouTube".into(),
        entries: (1..=24).map(entry).collect(),
        ..video()
    }
}

impl World {
    /// Methods that the first version of the engine did not have.
    pub fn answer_extras(&mut self, method: &str, params: Value) -> Answer {
        let id = params["id"].as_u64().unwrap_or(0);
        match method {
            "engine.when_done" => {
                let WhenDoneParams { action } = read(params)?;
                self.extras.status.when_done = action;
                // At once instead of after the last download, so that the warning can be seen.
                self.extras.status.when_done_at = (action != WhenDone::Nothing).then(|| now() + 60);
                Ok(self.tell_status())
            }
            "download.move" => {
                let MoveParams { to, .. } = read(params)?;
                self.change(id, |item| match to {
                    QueueMove::First => item.info.priority = Priority::High,
                    QueueMove::Last => item.info.priority = Priority::Low,
                    QueueMove::Earlier | QueueMove::Later => {}
                })
            }
            "download.start_at" => {
                let StartAtParams { start_at, .. } = read(params)?;
                self.change(id, |item| {
                    item.info.start_at = start_at;
                    item.info.state = DownloadState::Queued;
                    item.rest();
                })
            }
            "download.relocate" => {
                let RelocateParams { filename, directory, .. } = read(params)?;
                self.change(id, |item| {
                    item.info.filename = filename.unwrap_or(item.info.filename.clone());
                    item.info.directory = directory.unwrap_or(item.info.directory.clone());
                })
            }
            "download.renew" => {
                let RenewParams { url, .. } = read(params)?;
                self.change(id, |item| {
                    item.info.url = url;
                    (item.info.needs_new_link, item.info.awaits_link) = (false, false);
                    item.info.state = DownloadState::Downloading;
                    item.info.error = None;
                    item.pace = 4 * MB;
                })
            }
            "download.await_link" => {
                let AwaitLinkParams { awaits, .. } = read(params)?;
                self.change(id, |item| item.info.awaits_link = awaits)
            }
            "download.unpack" => self.change(id, |item| {
                let name = item.info.filename.split('.').next().unwrap_or_default().to_owned();
                item.info.unpacked = Some(item.info.directory.join(name));
            }),
            "links.read" => {
                let Text { text } = read(params)?;
                let is_link = |word: &&str| {
                    ["http://", "https://", "ftp://", "magnet:"].iter().any(|scheme| word.starts_with(scheme))
                };
                let links = text.split_whitespace().filter(is_link).flat_map(expand);
                Ok(json!(links.map(|url| link(&url)).collect::<Vec<_>>()))
            }
            "page.links" => {
                let PageParams { url, .. } = read(params)?;
                let base = url.trim_end_matches('/');
                let names =
                    ["handbook.pdf", "photos-2026.zip", "talk.mp4", "slides.pdf", "setup.exe", "about"];
                let links = (1..=60).map(|number| {
                    let name = names[number % names.len()];
                    Link { label: format!("Item {number}"), ..link(&format!("{base}/{number}/{name}")) }
                });
                Ok(json!(PageLinks { title: "Course material".into(), links: links.collect() }))
            }
            "media.inspect" => {
                let PageParams { url, .. } = read(params)?;
                if !self.extras.has_tools {
                    return Err((error_code::NEEDS_TOOLS, "the programs for videos are missing".into()));
                }
                match () {
                    () if url.contains("list") => Ok(json!(playlist())),
                    () if url.contains("login") => {
                        Err((error_code::NEEDS_LOGIN, "the site wants you to log in for this video".into()))
                    }
                    () if url.contains("nothing") => {
                        Err((error_code::NO_MEDIA, "there is no video on this page".into()))
                    }
                    () => Ok(json!(video())),
                }
            }
            "media.tools" => Ok(json!(self.extras.tools(self.ticks))),
            "media.install_tools" => {
                self.extras.tools_since = (!self.extras.has_tools).then_some(self.ticks);
                Ok(json!(self.extras.tools(self.ticks)))
            }
            "media.remove_tools" => {
                self.extras.has_tools = false;
                Ok(json!(self.extras.tools(self.ticks)))
            }
            "logins.list" => Ok(json!(self.extras.logins)),
            "logins.set" => {
                let LoginParams { host, username, .. } = read(params)?;
                self.extras.logins.retain(|login| login.host != host);
                self.extras.logins.push(Login { host, username });
                Ok(json!(self.extras.logins))
            }
            "logins.remove" => {
                let Host { host } = read(params)?;
                self.extras.logins.retain(|login| login.host != host);
                Ok(json!(self.extras.logins))
            }
            _ => Err((error_code::METHOD_NOT_FOUND, "unknown method".into())),
        }
    }

    pub fn tell_status(&mut self) -> Value {
        let status = json!(self.extras.status);
        self.tell(json!({"type": "status", "data": status}));
        status
    }
}

impl Item {
    pub fn make_video(&mut self, quality: &str) {
        let video = video();
        self.info.kind = Kind::Media;
        self.info.category = Some("video".into());
        self.info.url = video.url;
        self.details.sources.clear();
        self.details.connections.clear();
        self.details.map.clear();
        self.details.media = Some(MediaDetails {
            title: video.title,
            author: video.author,
            site: video.site,
            duration: video.duration,
            quality: quality.into(),
        });
    }
}
