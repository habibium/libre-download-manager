//! Finds other servers for the parts of a file, next to a running download. Whom it trusts is
//! described in docs/architecture.md.

mod fetch;
mod github;
mod link;
mod metalink;

use std::collections::VecDeque;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ldm_types::SourceRole;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::time::{sleep, timeout};
use url::Url;

use crate::engine::Handle;
use crate::http::{has_credentials, is_safe_header};
use crate::net::is_public;
use crate::segments::Own;
use crate::source::{Source, content_range, status_error};
use crate::store::{Published, Record, Remote};
use crate::transport::{Response, TransportError};
use crate::worker::{Shared, blocking};
use link::Link;

pub(crate) use fetch::Fetcher;
pub(crate) use github::GitHub;
use github::{NoChecksum, ReleaseFile};

/// With a checksum to rely on, one look at the mirror is enough.
const SAMPLE: u64 = 16 * 1024;
/// Without one, so many parts have to be the same as those of the origin.
const SAMPLES: usize = 5;
const TESTS_AT_ONCE: usize = 3;
/// More than these do not help with the usual number of connections.
const MAX_READY: usize = 4;
const MAX_CANDIDATES: usize = 12;
/// After so many that are much slower than the others, those have probably used up the line.
const MAX_SLOW: usize = 4;
/// Not worth the effort if less than this is missing.
const MIN_MISSING: u64 = 4 * 1024 * 1024;
/// Data from the origin to compare with, unless the file is small.
const MIN_COMPARABLE: u64 = 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(300);
const PATIENCE: Duration = Duration::from_secs(15);
const MAX_METALINK: usize = 1024 * 1024;
/// The origin says enough itself.
const ENOUGH_LINKS: usize = 3;

pub(crate) const SWITCHED_OFF: &str = "Mirrors are switched off in the settings";

/// As saved with a download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Mirror {
    pub url: String,
    pub role: SourceRole,
    /// By somebody else than the user.
    pub is_announced: bool,
    /// See [`crate::Route::public_only`].
    #[serde(default)]
    pub public_only: bool,
    /// Bytes in the finished file.
    #[serde(default)]
    pub downloaded: u64,
    /// It is not to be asked again.
    #[serde(default)]
    pub is_refused: bool,
    /// Why it was not used, or not any more. Fit for the user.
    #[serde(default)]
    pub note: Option<String>,
    /// A file with parts of this mirror did not match its checksum.
    #[serde(default)]
    pub is_suspect: bool,
}

impl Mirror {
    pub fn new(url: String, role: SourceRole, is_announced: bool) -> Self {
        Self {
            url,
            role,
            is_announced,
            public_only: false,
            downloaded: 0,
            is_refused: false,
            note: None,
            is_suspect: false,
        }
    }
}

/// What the first answer tells about other servers.
#[derive(Clone)]
pub(crate) struct Lead {
    steps: Vec<Step>,
    /// The origin is not on this computer or in its network, so nobody it knows should be.
    is_public: bool,
}

#[derive(Clone)]
struct Step {
    url: String,
    /// This step and all before it came over HTTPS.
    is_authentic: bool,
    links: Arc<[Link]>,
    /// It redirects, and to somewhere else for clients that ask for another type.
    negotiates: bool,
}

impl Lead {
    pub fn new(response: &Response) -> Self {
        let redirects = response.redirects.iter().map(|redirect| (&redirect.url, &redirect.headers, true));
        let mut all_https = true;
        let steps = redirects.chain([(&response.url, &response.headers, false)]);
        let steps = steps.map(|(url, headers, redirects)| {
            all_https &= url.starts_with("https:");
            let values = |wanted: &'static str| {
                headers.iter().filter(move |(name, _)| name == wanted).map(|(_, value)| value.as_str())
            };
            let varies = values("vary").flat_map(|value| value.split(','));
            Step {
                url: url.clone(),
                is_authentic: all_https,
                links: values("link").flat_map(link::parse).collect(),
                negotiates: redirects
                    && varies.into_iter().any(|name| name.trim().eq_ignore_ascii_case("accept")),
            }
        });
        let steps = steps.collect();
        let first = response.redirects.first().map_or(response.address, |redirect| redirect.address);
        let is_public = match first {
            Some(address) => is_public(address),
            None => !is_local_name(response.redirects.first().map_or(&response.url, |first| &first.url)),
        };
        Self { steps, is_public }
    }

    pub fn release_file(&self) -> Option<ReleaseFile> {
        self.steps.iter().find_map(|step| ReleaseFile::of(&step.url))
    }
}

/// For transports that do not tell the address.
fn is_local_name(url: &str) -> bool {
    match Url::parse(url).as_ref().ok().and_then(Url::host) {
        Some(url::Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(url::Host::Ipv4(address)) => !is_public(address.into()),
        Some(url::Host::Ipv6(address)) => !is_public(address.into()),
        None => true,
    }
}

/// Why a mirror is not used.
enum Objection {
    /// It will never do.
    Unsuitable(String),
    /// Maybe another time.
    Unavailable(String),
}

impl From<TransportError> for Objection {
    fn from(error: TransportError) -> Self {
        Self::Unavailable(error.message)
    }
}

/// Runs next to the download, which goes on whatever happens here.
#[derive(Clone)]
pub(crate) struct Scout {
    pub handle: Handle,
    pub shared: Arc<Shared>,
    /// The file as the origin describes it.
    pub remote: Remote,
    pub total: u64,
}

impl Scout {
    /// Tests the first `count` mirrors, those that the download had before anybody looked for more.
    pub async fn test_known(self, count: usize) {
        let (mirrors, objection) = self.handle.record(|record| (record.mirrors.clone(), objection(record)));
        let uses_announced = self.handle.settings().use_mirrors;
        let mut waiting = VecDeque::new();
        for (index, mirror) in mirrors.iter().enumerate().take(count) {
            let index = index + 1;
            match &objection {
                _ if mirror.is_refused => {}
                _ if mirror.is_announced && !uses_announced => self.leave_out(index, Some(SWITCHED_OFF)),
                Some(note) if mirror.is_announced => self.leave_out(index, Some(note)),
                _ => waiting.push_back(index),
            }
        }
        self.test_all(waiting).await;
    }

    /// Follows what the origin and GitHub say about mirrors. `has_checksum` learns when it is known
    /// whether there is one.
    pub async fn explore(self, lead: Lead, has_checksum: watch::Sender<bool>) {
        let settings = self.handle.settings();
        let fetcher = self.handle.fetcher(lead.is_public);
        let (candidates, objection) = match lead.release_file() {
            Some(file) => {
                // GitHub was asked without a login, so what it answers is known to everybody. Cookies
                // that came with the link change nothing about that, and no proxy gets to see them.
                let objection = self.ask_github(&file, &fetcher).await.err();
                let proxied = settings.github_proxies.iter().map(|proxy| format!("{proxy}/{}", file.url));
                let mirrors = proxied.map(|url| Mirror::new(url, SourceRole::Proxy, true));
                (mirrors.collect::<Vec<_>>(), objection)
            }
            None => {
                let candidates = self.follow_links(&lead, &fetcher).await;
                (candidates, self.handle.record(|record| objection(record)))
            }
        };
        let _ = has_checksum.send(true);
        drop(has_checksum);
        let mut waiting = VecDeque::new();
        // The origin has just sent us to one of them, so that one is in use already.
        let is_new = |mirror: &Mirror| lead.steps.iter().all(|step| step.url != mirror.url);
        for mirror in candidates.into_iter().filter(is_new).take(MAX_CANDIDATES) {
            if objection.is_some() && waiting.len() == MAX_READY {
                break;
            }
            waiting.extend(self.enlist(mirror, &fetcher));
        }
        match objection {
            Some(note) => waiting.into_iter().for_each(|index| self.leave_out(index, Some(&note))),
            None => self.test_all(waiting).await,
        }
    }

    /// The error says why the proxies may not take part. Fit for the user.
    async fn ask_github(&self, file: &ReleaseFile, fetcher: &Fetcher) -> Result<(), String> {
        let is_known = self.handle.record(|record| {
            !has_secrets(record) && record.published.as_ref().is_some_and(Published::is_proof)
        });
        if is_known {
            return Ok(());
        }
        let github = self.handle.github();
        match github.checksum(file, self.total, fetcher).await {
            Ok(checksum) => {
                self.handle.record(|record| record.learn(Published { checksum, is_authentic: true }));
                Ok(())
            }
            Err(NoChecksum::Unpublished) => Err("GitHub has no public checksum for this file".to_owned()),
            Err(NoChecksum::Refused) => Err("GitHub does not tell the checksum right now".to_owned()),
        }
    }

    async fn follow_links(&self, lead: &Lead, fetcher: &Fetcher) -> Vec<Mirror> {
        let has_secrets = self.handle.record(|record| has_secrets(record));
        let mut duplicates: Vec<(u32, String)> = Vec::new();
        let mut document = None;
        for step in &lead.steps {
            let resolve = |link: &Link| Url::parse(&step.url).and_then(|url| url.join(&link.target)).ok();
            for link in step.links.iter() {
                let Some(target) = resolve(link) else { continue };
                if link.is_duplicate() {
                    duplicates.push((link.priority, target.into()));
                } else if link.is_metalink() && step.is_authentic && document.is_none() {
                    document = Some(secure(target, &step.url));
                }
            }
        }
        duplicates.sort_by_key(|(priority, _)| *priority);
        let mut urls: Vec<String> = duplicates.into_iter().map(|(_, url)| url).collect();
        // Some servers have a Metalink, but only say that the answer depends on the wanted type.
        let negotiating = lead.steps.iter().find(|step| step.negotiates && step.is_authentic);
        let document =
            document.or_else(|| Url::parse(&negotiating?.url).ok().filter(|url| url.query().is_none()));
        let is_proven =
            self.handle.record(|record| record.published.as_ref().is_some_and(Published::is_proof));
        if let Some(document) = document
            && !has_secrets
            && document.scheme() == "https"
            && (!is_proven || urls.len() < ENOUGH_LINKS)
        {
            urls.extend(self.read_metalink(document.as_str(), fetcher).await.unwrap_or_default());
        }
        // Nobody else needs to see what a download over HTTPS is about.
        urls.retain(|url| url.starts_with("https:"));
        urls.into_iter().map(|url| Mirror::new(url, SourceRole::Mirror, true)).collect()
    }

    async fn read_metalink(&self, url: &str, fetcher: &Fetcher) -> Option<Vec<String>> {
        let headers = [("Accept", "application/metalink4+xml, application/metalink+xml;q=0.9")];
        let answer = fetcher.fetch(url, &headers, MAX_METALINK).await.ok()?;
        let is_metalink = answer.header("content-type").is_some_and(|kind| kind.contains("metalink"));
        if answer.status != 200 || !answer.is_authentic || !is_metalink {
            return None;
        }
        let name = self.handle.record(|record| record.filename.clone());
        let metalink = metalink::parse(std::str::from_utf8(&answer.body).ok()?, &name, self.total)?;
        if let Some(checksum) = metalink.checksum {
            self.handle.record(|record| record.learn(Published { checksum, is_authentic: true }));
        }
        Some(metalink.urls)
    }

    /// Adds a mirror to the download, unless it is there already. The order is the same in the
    /// record and in `Shared`, and parts of the file refer to it.
    fn enlist(&self, mut mirror: Mirror, fetcher: &Fetcher) -> Option<usize> {
        mirror.public_only = fetcher.public_only;
        let source = Arc::new(fetcher.source(&mirror.url, &[]));
        self.handle.record(|record| {
            let mut sources = self.shared.sources.lock().unwrap();
            if let Some(known) = record.mirrors.iter().position(|known| known.url == mirror.url) {
                // Switched off when it was found, for example.
                return Some(known + 1).filter(|&index| sources.is_left_out(index));
            }
            if record.url == mirror.url {
                return None;
            }
            let index = sources.add(source, mirror.role, mirror.is_announced);
            record.mirrors.push(mirror);
            Some(index)
        })
    }

    fn leave_out(&self, index: usize, note: Option<&str>) {
        let note = note.map(str::to_owned);
        self.handle.record(|record| {
            record.mirrors[index - 1].note = note.clone();
            self.shared.sources.lock().unwrap().leave_out(index, note);
        });
    }

    fn refuse(&self, index: usize, note: String, is_final: bool) {
        self.handle.record(|record| {
            let mirror = &mut record.mirrors[index - 1];
            (mirror.is_refused, mirror.note) = (is_final, Some(note.clone()));
            self.shared.sources.lock().unwrap().refuse(index, note);
        });
    }

    /// Until enough of them work. Later ones take the place of those that fail in the meantime.
    async fn test_all(&self, waiting: VecDeque<usize>) {
        let waiting = Mutex::new(waiting);
        // Not as tasks of their own, so that all of it ends together with this one.
        let tester = || async {
            loop {
                let (ready, slow) = {
                    let sources = self.shared.sources.lock().unwrap();
                    (sources.ready_mirrors(), sources.slow_mirrors())
                };
                if ready >= MAX_READY {
                    sleep(POLL_INTERVAL).await;
                    continue;
                }
                let Some(index) = waiting.lock().unwrap().pop_front() else { return };
                match slow >= MAX_SLOW && ready > 0 {
                    true => self.leave_out(index, None),
                    false => self.test(index).await,
                }
            }
        };
        let testers: [_; TESTS_AT_ONCE] = std::array::from_fn(|_| tester());
        let [first, second, third] = testers;
        tokio::join!(first, second, third);
    }

    async fn test(&self, index: usize) {
        let source = self.shared.sources.lock().unwrap().members()[index].source.clone();
        let (is_announced, is_covered) = self.handle.record(|record| {
            (
                record.mirrors[index - 1].is_announced,
                record.checksums().iter().any(|c| c.algorithm.is_strong()),
            )
        });
        if is_announced && self.shared.segments.lock().unwrap().missing() < MIN_MISSING {
            return self.leave_out(index, Some("Not needed for the little that is missing"));
        }
        if is_announced && !self.handle.settings().use_mirrors {
            return self.leave_out(index, Some(SWITCHED_OFF));
        }
        self.shared.sources.lock().unwrap().test(index);
        let result = if is_covered { self.look_at(&source).await } else { self.compare(&source).await };
        match result {
            Ok(remote) => {
                self.handle.record(|record| {
                    record.mirrors[index - 1].note = None;
                    self.shared.sources.lock().unwrap().admit(index, remote);
                });
                self.shared.sources_changed.notify_one();
            }
            Err(Objection::Unavailable(note)) => self.refuse(index, note, false),
            Err(Objection::Unsuitable(note)) => self.refuse(index, note, true),
        }
    }

    /// Asks for one part, to see that the mirror has a file of this length and sends parts of it.
    async fn look_at(&self, source: &Source) -> Result<Remote, Objection> {
        let length = SAMPLE.min(self.total);
        let start = random() % (self.total - length + 1);
        self.sample(source, start, start + length).await.map(|(remote, _)| remote)
    }

    /// Asks for several parts, which have to be the same as those that the origin has sent.
    async fn compare(&self, source: &Source) -> Result<Remote, Objection> {
        let own = loop {
            let own = self.shared.segments.lock().unwrap().own();
            if own.total() >= MIN_COMPARABLE.min(self.total / 4) && own.total() > 0 {
                break own;
            }
            sleep(POLL_INTERVAL).await;
        };
        let mut agreed: Option<Remote> = None;
        for _ in 0..SAMPLES {
            let Some((start, expected)) = self.read_sample(&own).await else { continue };
            let (remote, bytes) = self.sample(source, start, start + expected.len() as u64).await?;
            if bytes != expected || agreed.as_ref().is_some_and(|known| !known.is_same_version(&remote)) {
                return Err(Objection::Unsuitable("It has another version of the file".to_owned()));
            }
            agreed = Some(remote);
        }
        agreed.ok_or_else(|| Objection::Unavailable("It could not be compared with the origin".to_owned()))
    }

    /// Some bytes from the origin. Prefers those that differ from each other, because long stretches
    /// of zeros are the same in every version.
    async fn read_sample(&self, own: &Own) -> Option<(u64, Vec<u8>)> {
        let path = self.handle.record(|record| record.part_path())?;
        let places: Vec<(u64, u64)> = (0..8).filter_map(|_| own.pick(random(), SAMPLE)).collect();
        let read = move || {
            let mut sample = None;
            for (start, end) in places {
                let bytes = read_sample(&path, start, end - start)?;
                let is_telling = bytes.iter().any(|byte| *byte != bytes[0]);
                sample = Some((start, bytes));
                if is_telling {
                    break;
                }
            }
            sample.ok_or_else(|| io::ErrorKind::NotFound.into())
        };
        blocking(read).await.ok()
    }

    async fn sample(&self, source: &Source, start: u64, end: u64) -> Result<(Remote, Vec<u8>), Objection> {
        let answer = async {
            let mut response = source.get(Some((start, end)), None).await?;
            let total = content_range(&response).and_then(|(.., total)| total);
            let has_length = |length: Option<u64>| length.is_some_and(|length| length == self.total);
            let unsuitable = |note: &str| Err(Objection::Unsuitable(note.to_owned()));
            match response.status {
                206 if self.remote.is_replaced_by_message(&response) => {
                    return unsuitable("It sends a web page instead of the file");
                }
                206 if total.is_some() && !has_length(total) => {
                    return unsuitable("It has another version of the file");
                }
                206 if content_range(&response) != Some((start, end, Some(self.total))) => {
                    return unsuitable("It does not send what it was asked for");
                }
                206 => {}
                200 | 203 if self.remote.is_replaced_by_message(&response) => {
                    return unsuitable("It sends a web page instead of the file");
                }
                200 | 203 => return unsuitable("It cannot send parts of a file"),
                416 => return unsuitable("It has another version of the file"),
                _ => return Err(status_error(&response).0.into()),
            }
            let bytes = fetch::read(&mut response, (end - start) as usize).await?;
            if bytes.len() as u64 != end - start {
                return unsuitable("It does not send what it was asked for");
            }
            source.remember(&response);
            if let Some(address) = response.address {
                source.addresses().agrees(address);
            }
            Ok((Remote::new(&response, Some(self.total), true), bytes))
        };
        let late = || Err(Objection::Unavailable("the server does not respond".to_owned()));
        timeout(PATIENCE, answer).await.unwrap_or_else(|_| late())
    }
}

/// Why strangers may not take part in a download. Fit for the user.
fn objection(record: &Record) -> Option<String> {
    if has_secrets(record) {
        Some("Not used, because the download has cookies or other credentials".to_owned())
    } else if !record.published.as_ref().is_some_and(Published::is_proof) {
        Some("Not used, because the server publishes no SHA-256 checksum over HTTPS".to_owned())
    } else {
        None
    }
}

/// Anything in a request that is not harmless may be what gives access to the file.
fn has_secrets(record: &Record) -> bool {
    has_credentials(&record.url) || !record.headers.iter().all(|(name, _)| is_safe_header(name))
}

/// The address with HTTPS, if the server that refers to it is the same and speaks it.
fn secure(mut target: Url, from: &str) -> Url {
    let is_same_host =
        Url::parse(from).is_ok_and(|from| from.host() == target.host() && target.port().is_none());
    if is_same_host && target.scheme() == "http" {
        let _ = target.set_scheme("https");
    }
    target
}

pub(crate) fn read_sample(path: &Path, start: u64, length: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut bytes = vec![0; length as usize];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Good enough to make a mirror unable to foresee what it is asked for.
pub(crate) fn random() -> u64 {
    RandomState::new().hash_one(())
}
