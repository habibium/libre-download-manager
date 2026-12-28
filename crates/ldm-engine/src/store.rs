//! Saved state: `settings.json` and one `downloads/<id>.json` per download.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ldm_types::{DownloadId, DownloadState, Priority, Settings};
use serde::{Deserialize, Deserializer, Serialize};

use crate::checksum::{Checksum, announced};
use crate::disk;
use crate::engine::{MediaRecord, Plan, TorrentRecord, TrackerLists, likely_name};
use crate::logins::SavedLogin;
use crate::mirrors::Mirror;
use crate::segments::{Span, Stretch};
use crate::source::content_range;
use crate::statistics::Statistics;
use crate::transport::Response;

/// An engine that is just shutting down still holds the lock.
const LOCK_TIMEOUT: Duration = Duration::from_secs(3);

/// What the server said about the file, to recognise it again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Remote {
    pub total: Option<u64>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// Without parameters, in lower case.
    pub media_type: Option<String>,
    pub ranges: bool,
}

/// What login pages and error messages come as.
const MESSAGE_TYPES: [&str; 6] =
    ["application/json", "application/xhtml+xml", "application/xml", "text/html", "text/plain", "text/xml"];

impl Remote {
    pub fn new(response: &Response, total: Option<u64>, ranges: bool) -> Self {
        let header = |name| response.header(name).map(str::to_owned);
        Self {
            total,
            etag: header("etag"),
            last_modified: header("last-modified"),
            media_type: media_type(response),
            ranges,
        }
    }

    /// `If-Range` accepts strong validators only.
    pub fn if_range(&self) -> Option<&str> {
        match &self.etag {
            Some(etag) if !etag.starts_with("W/") => Some(etag),
            _ => self.last_modified.as_deref(),
        }
    }

    pub fn is_same_file(&self, response: &Response, total: Option<u64>) -> bool {
        self.same_validator(response) != Some(false)
            && !self.is_replaced_by_message(response)
            && (self.total.is_none() || total.is_none() || self.total == total)
    }

    /// Both descriptions come from the same server.
    pub fn is_same_version(&self, other: &Self) -> bool {
        match (&self.etag, &other.etag) {
            (Some(etag), Some(other)) => etag == other,
            _ => self.last_modified == other.last_modified,
        }
    }

    /// The server says itself that this is another version of the file.
    pub fn is_new_version(&self, response: &Response) -> bool {
        self.same_validator(response) == Some(false) && !self.is_replaced_by_message(response)
    }

    /// The answer is a page or message about the file rather than the file.
    pub fn is_replaced_by_message(&self, response: &Response) -> bool {
        let new = media_type(response);
        new != self.media_type
            && new.is_some_and(|new| MESSAGE_TYPES.contains(&new.as_str()))
            && self.same_validator(response) != Some(true)
    }

    /// The server says itself that this is the same version of the file.
    pub fn is_confirmed_by(&self, response: &Response) -> bool {
        self.same_validator(response) == Some(true)
    }

    /// `None` if there is nothing to compare.
    fn same_validator(&self, response: &Response) -> Option<bool> {
        let opaque = |etag: &str| etag.trim_start_matches("W/").to_owned();
        match (&self.etag, response.header("etag")) {
            (Some(old), Some(new)) => Some(opaque(old) == opaque(new)),
            _ => match (&self.last_modified, response.header("last-modified")) {
                (Some(old), Some(new)) => Some(old == new),
                _ => None,
            },
        }
    }
}

fn media_type(response: &Response) -> Option<String> {
    let essence = response.header("content-type")?.split(';').next()?.trim();
    (!essence.is_empty()).then(|| essence.to_ascii_lowercase())
}

/// What a server says about the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Published {
    pub checksum: Checksum,
    /// It came over HTTPS all the way, so nobody else can have made it up.
    pub is_authentic: bool,
}

impl Published {
    pub fn from_headers(response: &Response) -> Option<Self> {
        let redirects = response.redirects.iter().map(|redirect| (&redirect.url, &redirect.headers, true));
        // Some servers describe the part instead of the file.
        let is_whole = response.status == 200
            || content_range(response).is_some_and(|(start, end, total)| start == 0 && Some(end) == total);
        let last = is_whole.then_some((&response.url, &response.headers, false));
        let mut is_authentic = true;
        let mut best: Option<Self> = None;
        for (url, headers, is_redirect) in redirects.chain(last) {
            is_authentic &= url.starts_with("https:");
            if let Some(checksum) = announced(headers, is_redirect) {
                let published = Self { checksum, is_authentic };
                if best.as_ref().is_none_or(|best| published.is_better_than(best)) {
                    best = Some(published);
                }
            }
        }
        best
    }

    /// Whoever has it may take the file from anybody.
    pub fn is_proof(&self) -> bool {
        self.is_authentic && self.checksum.algorithm.is_strong()
    }

    pub fn is_better_than(&self, other: &Self) -> bool {
        (self.is_proof(), self.checksum.algorithm) > (other.is_proof(), other.checksum.algorithm)
    }
}

/// Holds cookies until the download is finished, so there is no `Debug`.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Record {
    pub id: DownloadId,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub directory: PathBuf,
    pub filename: String,
    /// Chosen by the user or the browser, so the server's suggestion is ignored.
    pub filename_fixed: bool,
    /// Name of the partial file in `directory`.
    pub part: Option<String>,
    pub remote: Option<Remote>,
    /// Length of the file that a client has verified. Nothing else will do.
    pub expected_size: Option<u64>,
    pub spans: Vec<Span>,
    /// What of them is not from the origin.
    #[serde(default)]
    pub foreign: Vec<Stretch>,
    pub connections: Option<u32>,
    pub speed_limit: u64,
    pub state: DownloadState,
    pub error: Option<String>,
    pub created_at: u64,
    pub finished_at: Option<u64>,
    /// Lower starts first.
    pub queue_position: u64,
    /// Set right before the partial file gets its final name.
    pub finalizing: bool,
    /// Another downloader is fetching the missing pieces.
    #[serde(default)]
    pub handed_over: bool,
    /// In a row, and none of them has come to an end yet.
    #[serde(default)]
    pub starts: u8,
    #[serde(default)]
    pub priority: Priority,
    /// Given by the user.
    #[serde(default, deserialize_with = "valid_or_none")]
    pub checksum: Option<Checksum>,
    /// For the version in `remote`.
    #[serde(default)]
    pub published: Option<Published>,
    /// [`Stretch::source`] is the place in here, counted from 1.
    #[serde(default)]
    pub mirrors: Vec<Mirror>,
    /// With parts from mirrors the file was damaged, so the rest comes from the origin alone.
    #[serde(default)]
    pub distrusts_mirrors: bool,
    /// How long it was running, and its highest speed.
    #[serde(default)]
    pub active_seconds: u64,
    #[serde(default)]
    pub peak_speed: u64,
    #[serde(default)]
    pub verified: bool,
    #[serde(default)]
    pub torrent: Option<TorrentRecord>,
    #[serde(default)]
    pub media: Option<MediaRecord>,
    #[serde(default)]
    pub plan: Plan,
    #[serde(default)]
    pub link: LinkRecord,
}

/// What an unfinished download has on disk.
pub(crate) enum Leftover {
    File(PathBuf),
    /// With everything in it.
    Folder(PathBuf),
    /// Of a file or a folder, on the way to another drive.
    Copy(PathBuf),
}

impl Leftover {
    pub fn delete(&self) -> io::Result<()> {
        ignore_missing(match self {
            Self::File(path) => fs::remove_file(path),
            Self::Folder(path) => fs::remove_dir_all(path),
            Self::Copy(path) => crate::moving::remove(path),
        })
    }
}

/// What there is to know about an address besides the file.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct LinkRecord {
    /// The page on which it was.
    pub page: Option<String>,
    /// The server refuses it, although it has worked before.
    pub needs_new: bool,
    /// The finished file is a web page, and the address did not look like one.
    pub is_page: bool,
    /// The folder for the finished file, if it cannot get there before that.
    pub move_later: Option<PathBuf>,
    /// The file is on its way there. Known before that begins, so that a crash in between loses nothing.
    pub moving_to: Option<Home>,
    /// Why the finished file is not in the folder of `move_later`.
    pub not_moved: Option<String>,
}

/// Where a file is, or will be.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Home {
    pub directory: PathBuf,
    pub filename: String,
    pub part: Option<String>,
    /// It is copied, because this is another drive. Until that is over, what is there is only a piece of it.
    #[serde(default)]
    pub is_copy: bool,
}

/// What belongs to a torrent, next to its record.
#[derive(Clone, Copy)]
pub(crate) enum Attachment {
    /// Of its `.torrent` file.
    Content,
    /// Which parts are on disk, as its client wrote it.
    Resume,
}

const ATTACHMENTS: [Attachment; 2] = [Attachment::Content, Attachment::Resume];

impl Attachment {
    fn extension(self) -> &'static str {
        match self {
            Self::Content => "torrent",
            Self::Resume => "resume",
        }
    }
}

/// A value from an older version must not cost the whole record.
fn valid_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Checksum>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text.and_then(|text| Checksum::parse(&text).ok()))
}

impl Record {
    /// Everything that a new one does not say differently.
    pub fn new(id: DownloadId, queue_position: u64) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        Self {
            id,
            url: String::new(),
            headers: Vec::new(),
            directory: PathBuf::new(),
            filename: String::new(),
            filename_fixed: false,
            part: None,
            remote: None,
            expected_size: None,
            spans: Vec::new(),
            foreign: Vec::new(),
            connections: None,
            speed_limit: 0,
            state: DownloadState::Queued,
            error: None,
            created_at: now,
            finished_at: None,
            queue_position,
            finalizing: false,
            handed_over: false,
            starts: 0,
            priority: Priority::Normal,
            checksum: None,
            published: None,
            mirrors: Vec::new(),
            distrusts_mirrors: false,
            active_seconds: 0,
            peak_speed: 0,
            verified: false,
            torrent: None,
            media: None,
            plan: Plan::default(),
            link: LinkRecord::default(),
        }
    }

    fn directories(&mut self) -> impl Iterator<Item = &mut PathBuf> {
        let LinkRecord { move_later, moving_to, .. } = &mut self.link;
        let next = moving_to.as_mut().map(|home| &mut home.directory);
        std::iter::once(&mut self.directory).chain(move_later.as_mut()).chain(next).chain(self.plan.places())
    }

    pub fn part_path(&self) -> Option<PathBuf> {
        self.part.as_ref().map(|part| self.directory.join(part))
    }

    /// The name of the file, or `None` if a torrent makes a folder. For its kind only, as that of a video is
    /// not known at first.
    pub fn content_name(&self) -> Option<&str> {
        if let Some(media) = self.media.as_ref().filter(|media| media.formats.is_none()) {
            return Some(likely_name(media.request.format));
        }
        let is_folder = self.torrent.as_ref().is_some_and(|torrent| torrent.is_folder);
        (!is_folder).then_some(self.filename.as_str())
    }

    /// To delete with the download. The client of torrents deletes theirs, as only it knows which
    /// files are not somebody else's.
    pub fn own_part(&self) -> Option<Leftover> {
        let part = self.part_path().filter(|_| self.torrent.is_none())?;
        Some(if self.media.is_some() { Leftover::Folder(part) } else { Leftover::File(part) })
    }

    /// An unfinished copy that a crash has left, if there is one. Forgets it.
    pub fn take_copy(&mut self) -> Option<Leftover> {
        let home = self.link.moving_to.take().filter(|home| home.is_copy)?;
        Some(Leftover::Copy(home.directory.join(home.part?)))
    }

    /// Cookies and passwords are not needed any more once the file is there. Whoever loads it again needs a
    /// saved login, or gives the password once more.
    pub fn forget_secrets(&mut self) {
        self.headers.clear();
        self.url = crate::links::without_password(&self.url);
        self.media.iter_mut().for_each(|media| media.request.cookies.clear());
    }

    pub fn has_needless_secrets(&self) -> bool {
        let is_referrer = |(name, _): &&(String, String)| name.eq_ignore_ascii_case("referer");
        let referrer = self.headers.iter().find(is_referrer).map(|(_, value)| value.as_str());
        let is_over = self.state == DownloadState::Completed;
        referrer.is_some_and(|page| crate::links::referrer_for(page, &self.url).as_deref() != Some(page))
            || is_over && (!self.headers.is_empty() || crate::links::without_password(&self.url) != self.url)
    }

    /// What the server may hear about the page, for a record that is older than this rule.
    pub fn trim_referrer(&mut self) {
        crate::http::trim_referrer(&mut self.headers, &self.url);
    }

    /// All that the finished file has to match. A strong one from the user settles it.
    pub fn checksums(&self) -> Vec<Checksum> {
        let is_settled = self.checksum.as_ref().is_some_and(|checksum| checksum.algorithm.is_strong());
        let published = self.published.as_ref().filter(|_| !is_settled).map(|published| &published.checksum);
        self.checksum.iter().chain(published).cloned().collect()
    }

    pub fn learn(&mut self, published: Published) {
        if self.published.as_ref().is_none_or(|known| published.is_better_than(known)) {
            self.published = Some(published);
        }
    }

    /// The file is complete, so the single stretches do not matter any more.
    pub fn count_shares(&mut self) {
        for stretch in std::mem::take(&mut self.foreign) {
            self.mirrors[stretch.source - 1].downloaded += stretch.end - stretch.start;
        }
    }

    /// The next file may be another version. Those that sent damaged data stay out of it.
    pub fn forget_version(&mut self) {
        self.published = None;
        self.spans.clear();
        self.foreign.clear();
        self.verified = false;
        self.distrusts_mirrors = false;
        self.mirrors.retain(|mirror| !mirror.is_announced || mirror.is_suspect);
        for mirror in self.mirrors.iter_mut().filter(|mirror| !mirror.is_suspect) {
            (mirror.is_refused, mirror.note) = (false, None);
        }
    }

    pub fn forget_progress(&mut self) {
        self.forget_version();
        self.part = None;
        self.remote = None;
        self.expected_size = None;
        self.finalizing = false;
        (self.link.needs_new, self.link.is_page) = (false, false);
        if let Some(torrent) = &mut self.torrent {
            (torrent.is_claimed, torrent.is_complete, torrent.downloaded) = (false, false, 0);
        }
        self.media.iter_mut().for_each(MediaRecord::forget_progress);
    }

    /// Unfinished without a transfer of our own.
    pub fn waits_elsewhere(&self) -> bool {
        self.state == DownloadState::Queued || self.handed_over && self.state.is_active()
    }

    pub fn downloaded(&self) -> u64 {
        self.spans.iter().map(|span| span.done - span.start).sum()
    }
}

pub(crate) struct Store {
    dir: PathBuf,
    /// Folders below it are saved relative to it.
    home: Option<PathBuf>,
    /// Keeps a second engine away from this state. `None` once closed.
    lock: Option<File>,
}

impl Store {
    pub fn open(dir: &Path, home: Option<PathBuf>) -> io::Result<Self> {
        create_private_dir(dir)?;
        create_private_dir(&dir.join("downloads"))?;
        let lock = private_file(&dir.join("engine.lock"), OpenOptions::new().create(true).truncate(false))?;
        let deadline = Instant::now() + LOCK_TIMEOUT;
        while let Err(error) = lock.try_lock() {
            match error {
                fs::TryLockError::WouldBlock if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                fs::TryLockError::WouldBlock => {
                    return Err(io::Error::new(
                        io::ErrorKind::ResourceBusy,
                        "the download engine is already running",
                    ));
                }
                fs::TryLockError::Error(error) => return Err(error),
            }
        }
        Ok(Self { dir: dir.to_owned(), home, lock: Some(lock) })
    }

    /// Leaves the state to another engine; nothing is written from here on.
    pub fn close(&mut self) {
        self.lock = None;
    }

    fn check_open(&self) -> io::Result<()> {
        match self.lock {
            Some(_) => Ok(()),
            None => Err(io::Error::other("the engine has been shut down")),
        }
    }

    fn make_portable(&self, directory: &mut PathBuf) {
        if let Some(home) = &self.home
            && let Ok(relative) = directory.strip_prefix(home)
        {
            *directory = relative.to_owned();
        }
    }

    fn make_absolute(&self, directory: &mut PathBuf) {
        if let Some(home) = &self.home {
            *directory = home.join(&directory);
        }
    }

    pub fn load_settings(&self) -> Option<Settings> {
        let mut settings: Settings = read_json(&self.dir.join("settings.json"))?;
        self.make_absolute(&mut settings.download_dir);
        Some(settings)
    }

    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        self.check_open()?;
        let mut settings = settings.clone();
        self.make_portable(&mut settings.download_dir);
        write_json(&self.dir.join("settings.json"), &settings)
    }

    pub fn load_statistics(&self) -> Statistics {
        read_json(&self.dir.join("statistics.json")).unwrap_or_default()
    }

    pub fn save_statistics(&self, statistics: &Statistics) -> io::Result<()> {
        self.check_open()?;
        write_json(&self.dir.join("statistics.json"), statistics)
    }

    pub fn load_logins(&self) -> Vec<SavedLogin> {
        read_json(&self.dir.join("logins.json")).unwrap_or_default()
    }

    pub fn save_logins(&self, logins: &[SavedLogin]) -> io::Result<()> {
        self.check_open()?;
        write_json(&self.dir.join("logins.json"), &logins)
    }

    pub fn load_trackers(&self) -> TrackerLists {
        read_json(&self.dir.join("trackers.json")).unwrap_or_default()
    }

    pub fn save_trackers(&self, lists: &TrackerLists) -> io::Result<()> {
        self.check_open()?;
        write_json(&self.dir.join("trackers.json"), lists)
    }

    pub fn load_downloads(&self) -> io::Result<Vec<Record>> {
        let mut records = Vec::new();
        let mut attachments = Vec::new();
        for entry in fs::read_dir(self.dir.join("downloads"))? {
            let path = entry?.path();
            if ATTACHMENTS.iter().any(|kind| path.extension().is_some_and(|other| other == kind.extension()))
            {
                attachments.push(path.clone());
            }
            if path.extension().is_some_and(|extension| extension == "json") {
                records.extend(read_json::<Record>(&path).map(|mut record| {
                    record.directories().for_each(|directory| self.make_absolute(directory));
                    record
                }));
            }
        }
        // Left by an engine that was killed in between. A new download may get the same number.
        let is_known = |path: &PathBuf| {
            records
                .iter()
                .any(|record: &Record| path.file_stem().is_some_and(|id| *id == *record.id.to_string()))
        };
        for orphan in attachments.iter().filter(|path| !is_known(path)) {
            let _ = fs::remove_file(orphan);
        }
        Ok(records)
    }

    pub fn attach(&self, id: DownloadId, kind: Attachment, content: &[u8]) -> io::Result<()> {
        self.check_open()?;
        write_private(&self.attachment_path(id, kind), content)
    }

    pub fn attachment(&self, id: DownloadId, kind: Attachment) -> Option<Vec<u8>> {
        fs::read(self.attachment_path(id, kind)).ok()
    }

    pub fn detach(&self, id: DownloadId, kind: Attachment) {
        if self.check_open().is_ok() {
            let _ = fs::remove_file(self.attachment_path(id, kind));
        }
    }

    fn attachment_path(&self, id: DownloadId, kind: Attachment) -> PathBuf {
        self.dir.join("downloads").join(format!("{id}.{}", kind.extension()))
    }

    pub fn save_download(&self, mut record: Record) -> io::Result<()> {
        self.check_open()?;
        record.directories().for_each(|directory| self.make_portable(directory));
        write_json(&self.download_path(record.id), &record)
    }

    pub fn delete_download(&self, id: DownloadId) -> io::Result<()> {
        self.check_open()?;
        ATTACHMENTS.iter().for_each(|&kind| self.detach(id, kind));
        ignore_missing(fs::remove_file(self.download_path(id)))
    }

    fn download_path(&self, id: DownloadId) -> PathBuf {
        self.dir.join("downloads").join(format!("{id}.json"))
    }
}

pub(crate) fn ignore_missing(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Unreadable files are set aside instead of stopping the engine.
fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("cannot read {}: {error}", path.display());
            }
            return None;
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Some(value),
        Err(error) => {
            eprintln!("ignoring damaged {}: {error}", path.display());
            let _ = fs::rename(path, path.with_extension("damaged"));
            None
        }
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    write_private(path, &serde_json::to_vec(value)?)
}

/// Atomic even across a power failure: the old version stays until the new one is on disk.
pub fn write_private(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let mut file = private_file(&temporary, OpenOptions::new().create(true).truncate(true))?;
    file.write_all(content)?;
    disk::sync_data(&file)?;
    drop(file);
    disk::replace(&temporary, path)
}

fn private_file(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(options, 0o600);
    options.write(true).open(path)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Files in there inherit its access rights.
#[cfg(windows)]
use ldm_windows::security::create_private_dir;
