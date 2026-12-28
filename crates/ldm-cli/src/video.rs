//! `ldm video` and `ldm video-tools`.

use std::io::{self, IsTerminal, Write};
use std::thread;
use std::time::Duration;

use ldm_ipc::protocol::*;
use ldm_ipc::types::{
    AddRequest, Cookie, MediaEntry, MediaPreview, MediaQuality, MediaRequest, MediaSettings, MediaTool,
    MediaTools, Subtitle, ToolOrigin, format,
};
use ldm_ipc::{Client, Error as IpcError};

use crate::add::{Adding, cookies, put, set_category};
use crate::args::{self, Tools};
use crate::look::{Ink, Line, span};
use crate::output::{clean, fit, width, wrap};
use crate::report::heading;
use crate::torrent::Selection;
use crate::{Error, connect, explain, print_json, secret, show};

/// Some sites want several answers before they tell anything.
const INSPECT_TIMEOUT: Duration = Duration::from_secs(180);
const POLL: Duration = Duration::from_secs(1);

pub fn video(options: args::Video) -> Result<bool, Error> {
    let cookies = options.cookies.as_ref().map(cookies).transpose()?.unwrap_or_default();
    let mut client = connect()?;
    if options.lists {
        return list(&mut client, &options, &cookies);
    }
    let mut template = AddRequest::default();
    put(&mut template, &options.placement, options.output.as_deref())?;
    set_category(&mut client, &mut template, &options.placement)?;
    let settings = client.call::<GetSettings>(Empty {})?.media;
    let media = request(&options, &settings, cookies);

    let tools = client.call::<GetMediaTools>(Empty {})?;
    if let Some(lack) = lack(&tools) {
        let size = format::size(tools.download_size);
        eprintln!("ldm: {lack}. 'ldm video-tools install' gets it ({size})");
    }
    let mut adding = Adding::new(client, &options.placement);
    for page in &options.pages {
        let preview = match inspect(&mut adding.client, page, &media.cookies) {
            Ok(preview) => preview,
            Err(Failure::Page(message)) => {
                adding.fail(page, &message);
                continue;
            }
            Err(Failure::Rest(error)) => return Err(error),
        };
        let template = AddRequest { media: Some(media.clone()), ..template.clone() };
        if preview.entries.is_empty() {
            let filename = template.filename.clone().or_else(|| file_name(&preview.title));
            let request = AddRequest { url: address(&preview, page), filename, ..template };
            adding.add(request, page)?;
            continue;
        }
        if options.output.is_some() {
            return Err(Error::Usage(
                "--output works with a single video, and this is a list of them".into(),
            ));
        }
        let folder = template.folder.clone().or_else(|| file_name(&preview.title));
        for entry in chosen(&preview.entries, options.items.as_ref()).map_err(Error::Failed)? {
            let request = AddRequest { folder: folder.clone(), ..entry_request(entry, template.clone()) };
            adding.add(request, &entry.url)?;
        }
    }
    adding.finish()
}

/// What the command line leaves out comes from the settings.
fn request(options: &args::Video, settings: &MediaSettings, cookies: Vec<Cookie>) -> MediaRequest {
    MediaRequest {
        format: options.format.unwrap_or(settings.format),
        max_height: options.quality.unwrap_or(settings.max_height),
        subtitles: options.subtitles.clone().unwrap_or_else(|| settings.subtitles.clone()),
        cookies,
    }
}

/// Not always the address that was asked about.
pub fn address(preview: &MediaPreview, page: &str) -> String {
    if preview.url.is_empty() { page.to_owned() } else { preview.url.clone() }
}

/// From a title. The engine makes a harmless name of it, with the right ending. Without one, the list shows
/// nothing but the name of the site until it is the turn of the video.
pub fn file_name(title: &str) -> Option<String> {
    // Slashes belong to the title here, and are no path.
    Some(title.trim().replace(['/', '\\'], "_")).filter(|title| !title.is_empty())
}

pub fn entry_request(entry: &MediaEntry, template: AddRequest) -> AddRequest {
    AddRequest { url: entry.url.clone(), filename: file_name(&entry.title), ..template }
}

fn chosen<'a>(entries: &'a [MediaEntry], items: Option<&Selection>) -> Result<Vec<&'a MediaEntry>, String> {
    let Some(indexes) = items.and_then(Selection::indexes) else { return Ok(entries.iter().collect()) };
    let entry = |index: u32| {
        let entry = entries.get(index as usize);
        entry.ok_or_else(|| format!("there is no video {}, only {}", index + 1, entries.len()))
    };
    indexes.into_iter().map(entry).collect()
}

enum Failure {
    /// Others may still work.
    Page(String),
    Rest(Error),
}

/// Asks for the programs if they are missing, and if there is somebody to ask.
fn inspect(client: &mut Client, page: &str, cookies: &[Cookie]) -> Result<MediaPreview, Failure> {
    let rest = |error: IpcError| Failure::Rest(error.into());
    if io::stderr().is_terminal() {
        eprintln!("Looking at {}", clean(&secret::mask(page)));
    }
    let mut may_ask = true;
    loop {
        client.set_timeout(Some(INSPECT_TIMEOUT)).map_err(|error| rest(error.into()))?;
        let params = PageParams { url: page.to_owned(), cookies: cookies.to_vec() };
        let error = match client.call::<InspectMedia>(params) {
            Ok(preview) => return Ok(preview),
            Err(IpcError::Rpc(error)) => error,
            Err(error) => return Err(rest(error)),
        };
        match error.code {
            error_code::NEEDS_TOOLS if may_ask => {
                may_ask = false;
                get_programs(client).map_err(Failure::Rest)?;
            }
            error_code::NEEDS_LOGIN if cookies.is_empty() => {
                let help = "Log in there with the browser and use the button of its extension, or pass its \
                            cookies with '--cookies FILE'";
                return Err(Failure::Page(format!("{}. {help}", explain(&error))));
            }
            _ => return Err(Failure::Page(explain(&error))),
        }
    }
}

fn get_programs(client: &mut Client) -> Result<(), Error> {
    let tools = client.call::<GetMediaTools>(Empty {})?;
    if !tools.is_supported {
        return Err(Error::Failed("this computer cannot run the programs that videos need".into()));
    }
    let what = need(&tools);
    if !secret::can_ask() {
        return Err(Error::Failed(format!("{what}. 'ldm video-tools install' gets them")));
    }
    eprintln!("{what}.");
    if !secret::confirm("Get them?")? {
        return Err(Error::Failed("without these programs, there are no videos".into()));
    }
    install(client)
}

fn missing(tools: &MediaTools) -> impl Iterator<Item = &MediaTool> {
    tools.tools.iter().filter(|tool| tool.origin == ToolOrigin::Missing)
}

/// Videos work, but not as well as they could.
pub fn lack(tools: &MediaTools) -> Option<String> {
    let fetches = tools.is_ready && tools.download_size > 0 && tools.progress.is_none();
    let missing = missing(tools).next().filter(|_| fetches)?;
    let why = missing.note.as_deref().unwrap_or("Without it, videos are not as good as they could be");
    Some(format!("{} is missing. {}", clean(&missing.name), clean(why)))
}

/// "Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub (72 MB)"
pub fn need(tools: &MediaTools) -> String {
    let missing: Vec<String> = missing(tools).map(|tool| clean(&tool.name)).collect();
    let size = match tools.download_size {
        0 => String::new(),
        size => format!(" ({})", format::size(size)),
    };
    let (names, are_free) = match missing.as_slice() {
        [] => ("programs".to_owned(), "They are free and come from their projects"),
        [one] => (one.clone(), "It is free and comes from its project"),
        [one, other] => (format!("{one} and {other}"), "Both are free and come from their projects"),
        [first @ .., last] => {
            (format!("{} and {last}", first.join(", ")), "All are free and come from their projects")
        }
    };
    format!("Videos need {names}. {are_free} on GitHub{size}")
}

fn install(client: &mut Client) -> Result<(), Error> {
    let shows = io::stderr().is_terminal();
    let mut tools = client.call::<InstallMediaTools>(Empty {})?;
    while let Some(progress) = tools.progress {
        if shows {
            eprint!("\rGetting the programs, {}", whole_percent(progress));
            io::stderr().flush()?;
        }
        thread::sleep(POLL);
        tools = client.call::<GetMediaTools>(Empty {})?;
    }
    if shows {
        eprint!("\r{:32}\r", "");
    }
    match tools.error {
        Some(error) => Err(Error::Failed(clean(&error))),
        None if !tools.is_ready => Err(Error::Failed("the programs for videos are still missing".into())),
        None => Ok(()),
    }
}

pub fn tools(action: Tools, json: bool, out: &mut impl Write) -> Result<(), Error> {
    let mut client = connect()?;
    let before = client.call::<GetMediaTools>(Empty {})?;
    if action == Tools::Install {
        if !before.is_supported {
            return Err(Error::Failed("this computer cannot run the programs that videos need".into()));
        }
        if before.download_size > 0 || before.progress.is_some() {
            install(&mut client)?;
        }
    }
    let tools = match action {
        Tools::Remove => client.call::<RemoveMediaTools>(Empty {})?,
        _ => client.call::<GetMediaTools>(Empty {})?,
    };
    if json {
        return Ok(print_json(out, &tools)?);
    }
    let page = show::page();
    let mut lines = tool_lines(&tools);
    if let Some(advice) = tool_advice(&tools) {
        lines.push(Line::new());
        lines.extend(wrap(&advice, page.width).into_iter().map(|line| vec![span(line, Ink::Plain)]));
    }
    show::print(lines, page, out)?;
    Ok(())
}

pub fn tool_lines(tools: &MediaTools) -> Vec<Line> {
    if !tools.is_supported {
        return vec![vec![span("This computer cannot run the programs that videos need.", Ink::Plain)]];
    }
    let names: Vec<String> = tools.tools.iter().map(|tool| clean(&tool.name)).collect();
    let name_width = names.iter().map(|name| width(name)).max().unwrap_or(0);
    let mut lines = Vec::new();
    for (tool, name) in tools.tools.iter().zip(&names) {
        let version = clean(tool.version.as_deref().unwrap_or_default());
        let state = match (tool.origin, tool.is_required) {
            (ToolOrigin::Missing, true) => "missing",
            (ToolOrigin::Missing, false) => "missing, but not always needed",
            (ToolOrigin::System, _) => "installed on this computer",
            (ToolOrigin::Own, _) => "fetched by this program",
            (ToolOrigin::Bundled, _) => "part of this program",
        };
        let state = if version.is_empty() { state.to_owned() } else { format!("{version}, {state}") };
        let ink = if tool.origin == ToolOrigin::Missing { Ink::Warn } else { Ink::Plain };
        lines.push(vec![span(format!("{}  ", fit(name, name_width)), Ink::Strong), span(state, ink)]);
        let mut about = clean(&tool.purpose);
        if let Some(note) = &tool.note {
            about = format!("{about}. {}", clean(note));
        }
        lines.push(vec![span(format!("{}  {about}", " ".repeat(name_width)), Ink::Faint)]);
    }
    lines.extend(tools.error.iter().map(|error| vec![span(clean(error), Ink::Bad)]));
    lines
}

fn tool_advice(tools: &MediaTools) -> Option<String> {
    Some(match (tools.is_ready, tools.download_size, tools.progress) {
        _ if !tools.is_supported => return None,
        (_, _, Some(progress)) => format!("Getting the programs, {}.", whole_percent(progress)),
        (false, _, _) => format!("{}. 'ldm video-tools install' gets them.", need(tools)),
        (true, 0, _) => return None,
        (true, size, _) => {
            format!("'ldm video-tools install' gets what is missing or old ({}).", format::size(size))
        }
    })
}

pub fn whole_percent(progress: f64) -> String {
    format!("{:.0}%", (progress * 100.0).floor())
}

fn list(client: &mut Client, options: &args::Video, cookies: &[Cookie]) -> Result<bool, Error> {
    let (mut previews, mut ok) = (Vec::new(), true);
    for page in &options.pages {
        match inspect(client, page, cookies) {
            Ok(preview) => previews.push(preview),
            Err(Failure::Page(message)) => {
                eprintln!("ldm: {}: {}", clean(&secret::mask(page)), clean(&message));
                ok = false;
            }
            Err(Failure::Rest(error)) => return Err(error),
        }
    }
    let mut out = io::stdout().lock();
    if options.placement.json {
        // The picture is of no use to a script, and fills the screen.
        previews.iter_mut().for_each(|preview| preview.thumbnail = None);
        print_json(&mut out, &previews)?;
        return Ok(ok);
    }
    let page = show::page();
    let sections = previews.iter().map(preview_lines);
    show::print(crate::report::join(sections), page, &mut out)?;
    Ok(ok)
}

/// "Blender · YouTube · 10 min 35 s"
pub fn about(preview: &MediaPreview) -> String {
    let length = match (preview.entries.len(), preview.duration) {
        (0, _) if preview.is_live => "Live".into(),
        (0, Some(seconds)) => format::duration(seconds),
        (0, None) => String::new(),
        (1, _) => "1 video".into(),
        (count, _) => format!("{count} videos"),
    };
    let parts = [clean(&preview.author), clean(&preview.site), length];
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// "1080p60 HDR". Empty if the site does not tell it.
pub fn quality_name(quality: &MediaQuality) -> String {
    if quality.height == 0 {
        return "Best".into();
    }
    let fps = if quality.fps > 30 { quality.fps.to_string() } else { String::new() };
    format!("{}p{fps}{}", quality.height, if quality.is_hdr { " HDR" } else { "" })
}

/// One for each language, those that people have written first.
pub fn subtitles(preview: &MediaPreview) -> Vec<&Subtitle> {
    let mut offered: Vec<&Subtitle> = Vec::new();
    for is_automatic in [false, true] {
        for subtitle in preview.subtitles.iter().filter(|subtitle| subtitle.is_automatic == is_automatic) {
            if !offered.iter().any(|known| known.language == subtitle.language) {
                offered.push(subtitle);
            }
        }
    }
    offered
}

/// "English", or "English, written by a program".
pub fn subtitle_name(subtitle: &Subtitle) -> String {
    let is_named = !subtitle.name.is_empty() && subtitle.name != subtitle.language;
    match (is_named, subtitle.is_automatic) {
        (true, true) => format!("{}, written by a program", clean(&subtitle.name)),
        (true, false) => clean(&subtitle.name),
        (false, true) => "written by a program".into(),
        (false, false) => String::new(),
    }
}

fn preview_lines(preview: &MediaPreview) -> Vec<Line> {
    let title = clean(&preview.title);
    let title = if title.is_empty() { "Without a title".into() } else { title };
    let mut lines = vec![heading(&title, ""), vec![span(about(preview), Ink::Faint)]];
    if !preview.entries.is_empty() {
        lines.push(Line::new());
        let digits = preview.entries.len().to_string().len().max(2);
        for (index, entry) in preview.entries.iter().enumerate() {
            let length = entry.duration.map(format::duration).unwrap_or_default();
            let text = format!("{:>digits$}  {length:>12}  {}", index + 1, clean(&entry.title));
            lines.push(vec![span(text, Ink::Plain)]);
        }
        return lines;
    }
    let size = |size: Option<u64>| size.map(format::size).unwrap_or_default();
    let mut rows: Vec<(String, String)> =
        preview.qualities.iter().map(|quality| (quality_name(quality), size(quality.size))).collect();
    rows.push(("Sound only".into(), size(preview.audio_size)));
    let offered = subtitles(preview);
    lines.extend([Line::new(), heading("Quality", "")]);
    lines.extend(rows.into_iter().map(|(name, size)| row(&name, &format!("{size:>9}"))));
    if !offered.is_empty() {
        lines.extend([Line::new(), heading("Subtitles", "")]);
        // Sites translate into a hundred languages; those that people have written count.
        const SHOWN: usize = 40;
        let left = offered.len().saturating_sub(SHOWN);
        let rows = offered.iter().take(SHOWN);
        lines.extend(rows.map(|subtitle| row(&clean(&subtitle.language), &subtitle_name(subtitle))));
        if left > 0 {
            lines.push(vec![span(format!("and {left} more, with '--json'"), Ink::Faint)]);
        }
    }
    lines
}

fn row(name: &str, value: &str) -> Line {
    vec![span(fit(name, 12), Ink::Plain), span(value, Ink::Plain)]
}

#[cfg(test)]
mod tests {
    use ldm_ipc::types::MediaFormat;

    use super::*;

    #[test]
    fn missing_programs_are_named() {
        let tool =
            |name: &str, is_required| MediaTool { name: name.into(), is_required, ..MediaTool::default() };
        let mut tools = MediaTools {
            is_supported: true,
            tools: vec![tool("yt-dlp", true), tool("FFmpeg", false)],
            download_size: 72_000_000,
            ..MediaTools::default()
        };
        assert_eq!(
            need(&tools),
            "Videos need yt-dlp and FFmpeg. Both are free and come from their projects on GitHub (72.0 MB)"
        );
        tools.tools[0].origin = ToolOrigin::System;
        assert!(need(&tools).starts_with("Videos need FFmpeg. It is free"));
        assert_eq!(lack(&tools), None);
        tools.is_ready = true;
        tools.tools[1].note = Some("Without it, many videos come in a low quality only".into());
        assert_eq!(
            lack(&tools).unwrap(),
            "FFmpeg is missing. Without it, many videos come in a low quality only"
        );
    }

    #[test]
    fn the_settings_fill_what_is_left_out() {
        let settings = MediaSettings {
            format: MediaFormat::Compatible,
            max_height: Some(720),
            subtitles: vec!["bn".into()],
            update_tools: true,
        };
        let request = |options: args::Video| super::request(&options, &settings, Vec::new());
        let plain = request(args::Video::default());
        assert_eq!((plain.format, plain.max_height), (MediaFormat::Compatible, Some(720)));
        assert_eq!(plain.subtitles, ["bn"]);
        let own = request(args::Video {
            format: Some(MediaFormat::Best),
            quality: Some(None),
            subtitles: Some(Vec::new()),
            ..args::Video::default()
        });
        assert_eq!((own.format, own.max_height, own.subtitles.len()), (MediaFormat::Best, None, 0));
    }

    #[test]
    fn every_language_is_offered_once() {
        let subtitle = |language: &str, name: &str, is_automatic| Subtitle {
            language: language.into(),
            name: name.into(),
            is_automatic,
        };
        let preview = MediaPreview {
            subtitles: vec![
                subtitle("en", "en", true),
                subtitle("de", "", true),
                subtitle("en", "English", false),
                subtitle("bn", "Bangla", true),
            ],
            ..MediaPreview::default()
        };
        let offered: Vec<String> =
            subtitles(&preview).iter().map(|s| format!("{}: {}", s.language, subtitle_name(s))).collect();
        assert_eq!(offered, ["en: English", "de: written by a program", "bn: Bangla, written by a program"]);
    }

    #[test]
    fn videos_of_a_playlist_are_counted_from_one() {
        let entry =
            |number: u32| MediaEntry { url: format!("https://v.example/{number}"), ..MediaEntry::default() };
        let entries: Vec<MediaEntry> = (1..=5).map(entry).collect();
        let urls = |items: Option<&str>| {
            let items = items.map(|items| Selection::parse(items).unwrap());
            chosen(&entries, items.as_ref()).map(|entries| {
                entries.iter().map(|entry| entry.url[18..].to_owned()).collect::<Vec<_>>().concat()
            })
        };
        assert_eq!(urls(None).as_deref(), Ok("12345"));
        assert_eq!(urls(Some("all")).as_deref(), Ok("12345"));
        assert_eq!(urls(Some("2-3,5")).as_deref(), Ok("235"));
        assert_eq!(urls(Some("6")), Err("there is no video 6, only 5".into()));
        assert_eq!(file_name(" AC/DC live "), Some("AC_DC live".into()));
        assert_eq!(file_name("  "), None);
    }
}
