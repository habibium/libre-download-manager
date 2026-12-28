//! Commands that only show something.

use std::io::{self, IsTerminal, Write};
use std::time::Duration;

use ldm_ipc::protocol::*;
use ldm_ipc::types::{DownloadId, TorrentFile, TorrentPreview, format};
use ldm_ipc::{Client, Paths};

use crate::args::{Completion, Torrent};
use crate::look::{Ink, Line, Look, span};
use crate::output::{clean, without_password};
use crate::report::{self, Page};
use crate::torrent::{self, Selection, Source, is_torrent_link};
use crate::{Error, about, advice, calendar, connect, platform, print_json};

const DEFAULT_WIDTH: usize = 80;
const MAX_WIDTH: usize = 120;
const GRAPH_HEIGHT: usize = 4;
/// Other users have to send the list of a magnet link.
const INSPECT_TIMEOUT: Duration = Duration::from_secs(120);

pub fn page() -> Page {
    let is_terminal = io::stdout().is_terminal() && platform::can_redraw();
    let columns = platform::terminal_size().filter(|&(columns, _)| is_terminal && columns > 0);
    // One column stays free: some terminals wrap as soon as the last one is used.
    let width = columns.map_or(DEFAULT_WIDTH, |(columns, _)| (columns - 1).clamp(40, MAX_WIDTH));
    Page { width, now: calendar::now(), look: Look::of_output(is_terminal) }
}

pub fn print(mut lines: Vec<Line>, page: Page, out: &mut impl Write) -> io::Result<()> {
    report::cut_lines(&mut lines, page);
    lines.iter().try_for_each(|line| writeln!(out, "{}", page.look.paint(line)))
}

pub fn info(id: DownloadId, json: bool, out: &mut impl Write) -> Result<(), Error> {
    let mut client = connect()?;
    let info = client.call::<Get>(Id { id }).map_err(|error| about(id, error))?;
    let details = client.call::<Details>(Id { id }).map_err(|error| about(id, error))?;
    if json {
        let info = without_password(info);
        print_json(out, &serde_json::json!({ "download": info, "details": details }))?;
        return Ok(());
    }
    let page = page();
    let categories = client.call::<GetSettings>(Empty {})?.categories;
    let mut top = vec![vec![span(clean(&info.filename), Ink::Strong)]];
    top.extend(report::status(&info, page));
    top.extend(advice::command(&info).iter().flat_map(|text| report::advice(text, page)));
    let overview = report::overview(&info, &details, &categories, page, GRAPH_HEIGHT);
    let peers = match &details.torrent {
        Some(torrent) if !torrent.peers.is_empty() => report::peers(&details, page),
        _ => Vec::new(),
    };
    Ok(print(report::join([top, overview, peers]), page, out)?)
}

pub fn files(
    target: Torrent,
    select: Option<Selection>,
    json: bool,
    out: &mut impl Write,
) -> Result<(), Error> {
    let mut client = connect()?;
    let id = match target {
        Torrent::Added(id) => id,
        Torrent::New(name) => {
            let preview = inspect(&mut client, &name)?;
            if json {
                return Ok(print_json(out, &preview)?);
            }
            let page = page();
            let count = report::heading(&clean(&preview.name), &format::size(preview.total));
            print(vec![count], page, out)?;
            return Ok(list_files(&preview.files, false, page, out)?);
        }
    };
    let details = client.call::<Details>(Id { id }).map_err(|error| about(id, error))?;
    let Some(torrent) = details.torrent else {
        return Err(Error::Failed(format!("download {id} is no torrent, so it is a single file")));
    };
    if torrent.files.is_empty() {
        return Err(Error::Failed("the list of files has not arrived yet. Try again in a moment".into()));
    }
    let mut files = torrent.files;
    if let Some(selection) = select {
        let indexes = selection.indexes_in(&files).map_err(Error::Failed)?;
        for file in &mut files {
            file.selected = indexes.contains(&file.index);
        }
        let changed = client.call::<SelectFiles>(SelectFilesParams { id, files: indexes });
        changed.map_err(|error| about(id, error))?;
    }
    if json {
        return Ok(print_json(out, &files)?);
    }
    Ok(list_files(&files, true, page(), out)?)
}

fn inspect(client: &mut Client, name: &str) -> Result<TorrentPreview, Error> {
    let source = torrent::source(name).map_err(|message| Error::Failed(clean(&message)))?;
    if matches!(&source, Source::Link(url) if !is_torrent_link(url)) {
        let message = "is neither the ID of a download nor a magnet link or .torrent file";
        return Err(Error::Usage(format!("'{}' {message}", clean(name))));
    }
    client.set_timeout(Some(INSPECT_TIMEOUT)).map_err(ldm_ipc::Error::from)?;
    Ok(client.call::<InspectTorrent>(source.into())?)
}

fn list_files(
    files: &[TorrentFile],
    with_progress: bool,
    page: Page,
    out: &mut impl Write,
) -> io::Result<()> {
    let digits = files.len().to_string().len().max(2);
    for file in files {
        let mark = if file.selected { "[x]" } else { "[ ]" };
        let done = match (file.downloaded * 100).checked_div(file.size) {
            _ if !with_progress => String::new(),
            Some(percent) => format!("  {percent:3}%"),
            None => "  100%".into(),
        };
        let size = format::size(file.size);
        let figures = format!("{:>digits$}  {mark}  {size:>9}{done}  ", file.index + 1);
        let ink = if file.selected { Ink::Plain } else { Ink::Faint };
        writeln!(out, "{}", page.look.paint(&vec![span(figures + &clean(&file.path), ink)]))?;
    }
    Ok(())
}

pub fn stats(days: usize, json: bool, out: &mut impl Write) -> Result<(), Error> {
    let mut client = connect()?;
    let stats = client.call::<GetStats>(Empty {})?;
    if json {
        return Ok(print_json(out, &stats)?);
    }
    let missing = report::missing(&client.call::<List>(Empty {})?);
    let page = page();
    let sections = [
        report::totals(&stats, page),
        report::days(&stats, days, page),
        report::free_space(&stats, missing, page),
    ];
    Ok(print(report::join(sections), page, out)?)
}

/// Must not start an engine just because somebody presses Tab.
pub fn complete(what: Completion, out: &mut impl Write) -> Result<(), Error> {
    let Ok(mut client) = Client::connect(&Paths::from_env().socket) else { return Ok(()) };
    client.set_timeout(Some(Duration::from_secs(1))).map_err(ldm_ipc::Error::from)?;
    let rows: Vec<(String, String)> = match what {
        Completion::Ids => {
            let downloads = client.call::<List>(Empty {})?;
            downloads.into_iter().map(|info| (info.id.to_string(), info.filename)).collect()
        }
        Completion::Categories => {
            let settings = client.call::<GetSettings>(Empty {})?;
            settings.categories.into_iter().map(|category| (category.id, category.name)).collect()
        }
        Completion::Logins => {
            let logins = client.call::<ListLogins>(Empty {})?;
            logins.into_iter().map(|login| (login.host, login.username)).collect()
        }
    };
    for (value, name) in rows {
        writeln!(out, "{}\t{}", clean(&value), clean(&name))?;
    }
    Ok(())
}
