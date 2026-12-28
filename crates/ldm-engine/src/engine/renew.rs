//! Links that are known already, and new ones for downloads whose link has stopped working.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use ldm_types::{AddRequest, DownloadId, DownloadInfo, DownloadState, EngineEvent, Kind};
use tokio::time::{Instant, sleep, timeout};

use super::{Engine, Entry, Inner, State, referring_page, request_headers, run_blocking};
use crate::error::Error;
use crate::mirrors::{random, read_sample};
use crate::segments::Segments;
use crate::source::{accepts_ranges, content_range};
use crate::store::{Record, Remote};
use crate::transfer::suggested_name;
use crate::transport::{Body, BoxFuture, Response, TransportError};
use crate::{Result, filename, links};

/// So much of the file has to be the same as what is there, at its start and at further places.
const START: usize = 64 * 1024;
const SAMPLE: u64 = 16 * 1024;
const SAMPLES: usize = 3;
const READ_TIMEOUT: Duration = Duration::from_secs(30);

const OTHER_FILE: &str = "this link leads to another file";

/// A new address and what its server has answered.
struct Offer {
    url: String,
    headers: Vec<(String, String)>,
    page: Option<String>,
    response: Response,
    length: Option<u64>,
}

/// What a verified add is about.
pub(super) enum Match {
    /// This download has waited for it.
    Renewed(DownloadId),
    New(Response),
}

/// What is there of a download, to compare it with.
struct Progress {
    remote: Remote,
    part: PathBuf,
    segments: Segments,
}

fn page_of(request: &AddRequest) -> Option<String> {
    referring_page(request).and_then(links::page_address)
}

impl Engine {
    /// Goes on from a new address, if it leads to the same file. Only the address, cookies, headers,
    /// referrer and user agent of the request count.
    pub async fn renew(&self, id: DownloadId, request: AddRequest) -> Result<DownloadInfo> {
        let headers = request_headers(&request)?;
        let url = links::parse(&request.url)?;
        let request = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            entry.check_renewable()?;
            let total = entry.record.remote.as_ref().and_then(|remote| remote.total);
            // A page in place of the file is told by its name.
            AddRequest { expected_size: total, filename: Some(entry.record.filename.clone()), ..request }
        };
        let (response, length) = self.verify(&request, &url, &headers).await?;
        // Only now, because a server may take its time, and others may want to pause the download.
        let _turn = self.inner.turn(id).await?;
        self.inner.lock().entry(id)?.check_renewable()?;
        let page = page_of(&request);
        match self.inner.take_offer(id, Offer { url, headers, page, response, length }).await? {
            None => self.get(id),
            Some(_) => Err(Error::Rejected(OTHER_FILE.into())),
        }
    }

    /// The next verified add that fits renews this download, for [`super::EngineConfig::link_patience`].
    pub async fn await_link(&self, id: DownloadId, awaits: bool) -> Result<DownloadInfo> {
        let patience = self.inner.link_patience;
        let until = awaits.then(|| Instant::now() + patience);
        let info = {
            let mut state = self.inner.lock();
            let entry = state.entry(id)?;
            if awaits {
                entry.check_renewable()?;
            }
            entry.awaits_until = until;
            self.inner.send(EngineEvent::Updated(entry.info()));
            entry.info()
        };
        if until.is_some() {
            let inner = Arc::downgrade(&self.inner);
            self.inner.runtime.spawn(async move {
                sleep(patience).await;
                let Some(inner) = inner.upgrade() else { return };
                let mut state = inner.lock();
                if let Ok(entry) = state.entry(id)
                    && entry.awaits_until == until
                {
                    entry.awaits_until = None;
                    inner.send(EngineEvent::Updated(entry.info()));
                }
            });
        }
        Ok(info)
    }

    /// Looks for a download that has waited for this link.
    pub(super) async fn renew_awaiting(
        &self,
        request: &AddRequest,
        url: &str,
        headers: &[(String, String)],
        response: Response,
        length: Option<u64>,
    ) -> Result<Match> {
        let names =
            [request.filename.as_deref().and_then(filename::sanitize), Some(suggested_name(&response))];
        let candidates: Vec<DownloadId> = {
            let state = self.inner.lock();
            let waiting = state.downloads.values().filter(|entry| entry.awaits_link());
            waiting.filter(|entry| entry.fits(&names, length)).map(|entry| entry.record.id).collect()
        };
        let page = page_of(request);
        let mut offer = Offer { url: url.to_owned(), headers: headers.to_vec(), page, response, length };
        for id in candidates {
            let Ok(_turn) = self.inner.turn(id).await else { continue };
            if !self
                .inner
                .lock()
                .entry(id)
                .is_ok_and(|entry| entry.awaits_link() && entry.check_renewable().is_ok())
            {
                continue;
            }
            match self.inner.take_offer(id, offer).await? {
                None => return Ok(Match::Renewed(id)),
                Some(refused) => offer = refused,
            }
        }
        Ok(Match::New(offer.response))
    }
}

impl State {
    /// The latest download from this address.
    pub(super) fn find_known(&self, url: &str, is_media: bool, awaits_too: bool) -> Option<DownloadId> {
        let wanted = links::identity(url);
        let is_it = |entry: &&Entry| {
            (awaits_too || !entry.awaits_link())
                && links::identity(&entry.record.url) == wanted
                && (entry.info().kind == Kind::Media) == is_media
        };
        self.downloads.values().rev().find(is_it).map(|entry| entry.record.id)
    }
}

impl Entry {
    pub(super) fn awaits_link(&self) -> bool {
        self.awaits_until.is_some_and(|until| Instant::now() < until)
    }

    fn check_renewable(&self) -> Result<()> {
        match self.info().kind {
            Kind::Http if self.record.state == DownloadState::Completed => {
                Err(Error::WrongState("this download is already finished"))
            }
            Kind::Http => Ok(()),
            Kind::Torrent => Err(Error::WrongState("a torrent needs no new link")),
            Kind::Media => Err(Error::WrongState("a video needs no new link, only another attempt")),
        }
    }

    fn fits(&self, names: &[Option<String>], length: Option<u64>) -> bool {
        let known = self.record.remote.as_ref().and_then(|remote| remote.total);
        let own = without_number(&self.record.filename);
        // Another length says more than the same name.
        match (known, length) {
            (Some(known), Some(length)) => known == length,
            _ => names.iter().flatten().any(|name| without_number(name) == own),
        }
    }

    fn progress(&self) -> Option<Progress> {
        let record = &self.record;
        let segments = match &self.live {
            Some(live) => {
                let segments = live.shared.segments.lock().unwrap();
                Segments::from_spans(&segments.spans(), segments.foreign())
            }
            None => Segments::from_spans(&record.spans, &record.foreign),
        };
        let remote = record.remote.clone()?;
        (segments.received() > 0).then_some(Progress { remote, part: record.part_path()?, segments })
    }
}

impl Inner {
    /// Call with the turn of the download. Returns the offer if it is about another file.
    async fn take_offer(self: &Arc<Self>, id: DownloadId, mut offer: Offer) -> Result<Option<Offer>> {
        let progress = self.lock().entry(id)?.progress();
        if let Some(progress) = &progress
            && !self.is_same_file(progress, &mut offer).await
        {
            return Ok(Some(offer));
        }
        let was_running = self.lock().entry(id)?.live.is_some();
        if was_running && !self.stop(&[id], DownloadState::Paused).await {
            return Err(Error::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the drive with this file does not respond. Try again when it does",
            )));
        }
        {
            let mut state = self.lock();
            let (is_held, position) = (state.held || state.shutting_down, state.take_queue_position());
            if state.entry(id)?.record.state != DownloadState::Queued {
                // As if it was resumed by hand.
                state.waive_plans(id)?;
            }
            let entry = state.entry(id)?;
            let was_waiting = entry.record.state == DownloadState::Queued;
            entry.awaits_until = None;
            // It may have finished just before it could be stopped.
            if entry.record.state == DownloadState::Completed {
                self.send(EngineEvent::Updated(entry.info()));
                return Ok(None);
            }
            entry.record.take_link(&offer);
            entry.record.state = DownloadState::Queued;
            if !was_waiting && !was_running {
                entry.record.queue_position = position;
            }
            if was_waiting || is_held {
                self.send(EngineEvent::Updated(entry.info()));
            } else {
                // Links like that may not work for long, so it does not queue.
                self.start(entry);
                self.measure_regularly(&mut state);
            }
            self.start_queued(&mut state);
        }
        let _ = self.save(id).await;
        Ok(None)
    }

    async fn is_same_file(self: &Arc<Self>, progress: &Progress, offer: &mut Offer) -> bool {
        let known = &progress.remote;
        if known.total.is_some() && known.total != offer.length
            || known.is_replaced_by_message(&offer.response)
        {
            return false;
        }
        if known.is_confirmed_by(&offer.response) {
            return true;
        }
        let stretches = progress.segments.own();
        let is_from_start = match offer.response.status {
            206 => content_range(&offer.response).is_some_and(|(start, ..)| start == 0),
            _ => true,
        };
        if is_from_start && let Some(length) = stretches.length_at_start() {
            let wanted = START.min(usize::try_from(length).unwrap_or(START));
            let part = progress.part.clone();
            let own = run_blocking(&self.runtime, move || read_sample(&part, 0, wanted as u64)).await;
            let start = self.peek(offer, wanted).await;
            if own.ok().is_none_or(|own| start.is_none_or(|start| start != own)) {
                return false;
            }
        } else if offer.response.status != 206 {
            // Nothing can be compared, but without parts there is nothing to go on with either.
            return true;
        }
        if offer.response.status != 206 {
            return true;
        }
        // Many files begin alike, so further places have to be the same as well.
        for _ in 0..SAMPLES {
            let Some((start, end)) = stretches.pick(random(), SAMPLE) else { continue };
            let part = progress.part.clone();
            let own = run_blocking(&self.runtime, move || read_sample(&part, start, end - start)).await;
            let source = self.source(offer.url.clone(), offer.headers.clone());
            let theirs = async move {
                let response = source.get(Some((start, end)), None).await.ok()?;
                let is_right =
                    content_range(&response).is_some_and(|(from, to, _)| (from, to) == (start, end));
                let read = response.read_all((end - start) as usize);
                timeout(READ_TIMEOUT, read).await.ok()?.ok().filter(|_| is_right)
            };
            let theirs = self.runtime.spawn(theirs).await.ok().flatten();
            if theirs.is_none() || theirs != own.ok() {
                return false;
            }
        }
        true
    }

    /// The first bytes of the answer, which stay in it.
    async fn peek(&self, offer: &mut Offer, length: usize) -> Option<Vec<u8>> {
        let body = std::mem::replace(&mut offer.response.body, Box::new(Peeked::default()));
        let mut body = Peeked { read: Vec::new(), rest: Some(body) };
        let reading = async move {
            let mut start = Vec::new();
            let result = timeout(READ_TIMEOUT, async {
                while start.len() < length {
                    let Some(chunk) = body.next().await? else { break };
                    start.extend_from_slice(&chunk);
                    body.read.push(chunk);
                }
                Ok::<_, TransportError>(())
            });
            let is_read = matches!(result.await, Ok(Ok(())));
            body.read.reverse();
            start.truncate(length);
            (body, is_read.then_some(start))
        };
        // Spawned because the caller may be outside of Tokio, which timeouts do not survive.
        let (body, start) = self.runtime.spawn(reading).await.ok()?;
        offer.response.body = Box::new(body);
        start
    }
}

impl Record {
    fn take_link(&mut self, offer: &Offer) {
        let Offer { url, headers, page, response, length } = offer;
        self.url.clone_from(url);
        self.headers.clone_from(headers);
        self.error = None;
        self.finished_at = None;
        self.handed_over = false;
        self.link.needs_new = false;
        if page.is_some() {
            self.link.page.clone_from(page);
        }
        if self.remote.is_some() {
            let ranges = match response.status {
                206 => content_range(response).is_some_and(|(.., total)| total.is_some()),
                _ => length.is_some() && accepts_ranges(response),
            };
            // From here on, the words of the new server count.
            self.remote = Some(Remote::new(response, *length, ranges));
        }
    }
}

/// "a (2).zip" is a second "a.zip", for the browser as for the engine.
fn without_number(name: &str) -> String {
    let (stem, extension) = filename::split_extension(name);
    let base = stem.strip_suffix(')').and_then(|stem| stem.rsplit_once(" ("));
    let base =
        base.filter(|(_, number)| !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit()));
    format!("{}{extension}", base.map_or(stem, |(base, _)| base)).to_lowercase()
}

/// A body of which something was read already.
#[derive(Default)]
struct Peeked {
    /// The last one comes first.
    read: Vec<Bytes>,
    rest: Option<Box<dyn Body>>,
}

impl Peeked {
    async fn next(&mut self) -> Result<Option<Bytes>, TransportError> {
        match &mut self.rest {
            Some(rest) => rest.chunk().await,
            None => Ok(None),
        }
    }
}

impl Body for Peeked {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Bytes>, TransportError>> {
        Box::pin(async move {
            match self.read.pop() {
                Some(chunk) => Ok(Some(chunk)),
                None => self.next().await,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_have_the_same_name() {
        for (a, b) in [("a.zip", "a (2).zip"), ("A.tar.gz", "a (10).tar.gz"), ("a", "a (1)")] {
            assert_eq!(without_number(a), without_number(b));
        }
        for (a, b) in [("a.zip", "a (x).zip"), ("a.zip", "a.7z"), ("a.zip", "a ().zip")] {
            assert_ne!(without_number(a), without_number(b));
        }
    }
}
