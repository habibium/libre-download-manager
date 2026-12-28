//! Commands that change a single download.

use std::io::Write;
use std::path::Path;

use ldm_ipc::protocol::*;
use ldm_ipc::types::{DownloadId, DownloadInfo, DownloadState, QueueMove};
use ldm_ipc::{Client, Error as IpcError};

use crate::args::{NewLink, When};
use crate::output::clean;
use crate::{Error, about, add, connect, for_each, platform};

pub fn rename(id: DownloadId, name: String, out: &mut impl Write) -> Result<(), Error> {
    let params = RelocateParams { id, filename: Some(name), directory: None };
    let info = relocate(&mut connect()?, params).map_err(|error| about(id, error))?;
    writeln!(out, "Renamed {id}: {}", clean(&info.filename))?;
    Ok(())
}

/// Another drive can take as long as copying does.
fn relocate(client: &mut Client, params: RelocateParams) -> Result<DownloadInfo, IpcError> {
    client.set_timeout(None)?;
    client.call::<Relocate>(params)
}

pub fn move_to(ids: &[DownloadId], folder: &Path, out: &mut impl Write) -> Result<bool, Error> {
    let directory = add::absolute(folder)?;
    for_each(ids, out, |client, id| {
        let params = RelocateParams { id, filename: None, directory: Some(directory.clone()) };
        let info = relocate(client, params)?;
        Ok(format!("Moved {id}: {}", clean(&info.path().to_string_lossy())))
    })
}

pub fn unpack(ids: &[DownloadId], out: &mut impl Write) -> Result<bool, Error> {
    for_each(ids, out, |client, id| {
        let info = client.call::<Unpack>(Id { id })?;
        Ok(format!("Unpacking {id}: {}. 'ldm follow {id}' shows how far it is", clean(&info.filename)))
    })
}

pub fn start(ids: &[DownloadId], when: &When, out: &mut impl Write) -> Result<bool, Error> {
    for_each(ids, out, |client, id| {
        let info = match when {
            When::Now => {
                let info = client.call::<Get>(Id { id })?;
                if info.state == DownloadState::Queued && !add::is_planned(&info) {
                    let help = "waits for others to end. 'ldm priority' and 'ldm queue' bring it forward";
                    return Ok(format!("{} {id} {help}", clean(&info.filename)));
                }
                client.call::<Resume>(Id { id })?
            }
            When::At(at) => client.call::<SetStartAt>(StartAtParams { id, start_at: Some(*at) })?,
            When::Next => {
                let info = client.call::<SetStartAt>(StartAtParams { id, start_at: None })?;
                // Without a time, it stays paused or failed.
                if info.state.can_resume() { client.call::<Resume>(Id { id })? } else { info }
            }
        };
        let name = clean(&info.filename);
        Ok(match info.state {
            DownloadState::Queued => format!("{id}: {name} · {}", clean(&info.text.status)),
            _ => format!("Started {id}: {name}"),
        })
    })
}

pub fn queue(id: DownloadId, to: QueueMove, out: &mut impl Write) -> Result<(), Error> {
    let moved = connect()?.call::<MoveInQueue>(MoveParams { id, to });
    let info = moved.map_err(|error| about(id, error))?;
    let place = match to {
        QueueMove::First => "to the top of",
        QueueMove::Earlier => "up in",
        QueueMove::Later => "down in",
        QueueMove::Last => "to the end of",
    };
    writeln!(out, "Moved {id} {place} the queue: {}", clean(&info.filename))?;
    Ok(())
}

pub fn renew(id: DownloadId, link: NewLink, out: &mut impl Write) -> Result<(), Error> {
    let mut client = connect()?;
    match link {
        NewLink::Link(url, identity) => {
            let known = add::identified(url, &identity)?;
            let params = RenewParams {
                id,
                url: known.url,
                headers: known.headers,
                cookies: known.cookies,
                referrer: known.referrer,
                user_agent: known.user_agent,
            };
            let info = client.call::<Renew>(params).map_err(|error| about(id, error))?;
            writeln!(out, "Goes on with the new link {id}: {}", clean(&info.filename))?;
        }
        NewLink::FromBrowser => {
            let info = client
                .call::<AwaitLink>(AwaitLinkParams { id, awaits: true })
                .map_err(|error| about(id, error))?;
            writeln!(
                out,
                "Click the download “{}” in the browser within ten minutes.",
                clean(&info.filename)
            )?;
            if let Some(page) = info.page.filter(|page| platform::is_web_page(page)) {
                writeln!(out, "Its page is {}", clean(&page))?;
                // Without a desktop, the address has to do.
                let _ = platform::open(&page);
            }
        }
    }
    Ok(())
}
