//! One video, from its page to a file in the folder of the job.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use ldm_engine::types::MediaFormat;
use ldm_engine::{MediaError, MediaErrorKind, MediaFacts, MediaJob, MediaOutcome, MediaPhase};
use tokio::sync::watch;
use tokio::task::spawn_blocking;
use tokio::time::{Instant, MissedTickBehavior, interval};

use crate::arguments::{self, Download, NAME};
use crate::desk::{Desk, nonce};
use crate::page::{Format, Page};
use crate::process::{Call, Event, Line, Running};
use crate::programs::Kit;
use crate::progress::{Progress, Report};
use crate::proxy::{Way, way};
use crate::trouble::{Stage, judge};
use crate::{Inner, Patience};

const TICK: Duration = Duration::from_millis(500);
/// A site that wants more is not worth the wait, or it was not yt-dlp that said so.
const LONGEST_PAUSE: Duration = Duration::from_secs(3600);
const JOINING: &str = "Joining picture and sound";
const CONVERTING: &str = "Converting to MP3";
const FINISHING: &str = "Finishing the file";
const RECORDING: &str = "Finishing the recording";
/// Its name while it is made of a recording that was cut off.
const REPAIRED: &str = "media.repaired";

/// How a run of yt-dlp came to its end.
enum End {
    Complete(PathBuf),
    Stopped,
    /// Another limit holds, or the data was of other formats.
    Again,
    Failed(MediaError),
}

struct Fetch {
    inner: Arc<Inner>,
    job: MediaJob,
    kit: Kit,
    progress: Progress,
    facts: Option<MediaFacts>,
    is_fragmented: bool,
    with_cookies: bool,
    way: Way,
}

pub async fn fetch(inner: Arc<Inner>, mut job: MediaJob) -> MediaOutcome {
    let kit = tokio::select! {
        () = stopped(&mut job.stop) => return MediaOutcome::Stopped,
        kit = inner.programs.kit(&job.context.state) => kit,
    };
    if kit.yt_dlp.is_none() {
        let message = "the programs for videos are missing";
        return MediaOutcome::Failed(MediaError::new(MediaErrorKind::NeedsTools, message));
    }
    if job.request.format == MediaFormat::Mp3 && kit.ffmpeg.is_none() {
        let message = "an MP3 can only be made with FFmpeg, which is not there";
        return MediaOutcome::Failed(MediaError::new(MediaErrorKind::Refused, message));
    }
    inner.installer.keep_current(&job.context, &kit);
    let way = match way(&job.context.proxy, &job.url).await {
        Ok(way) => way,
        Err(error) => return MediaOutcome::Failed(error),
    };
    let with_cookies = job.needs_cookies && !job.request.cookies.is_empty();
    let progress = Progress::default();
    let mut fetch = Fetch { inner, job, kit, progress, facts: None, is_fragmented: false, with_cookies, way };
    if fetch.job.was_live
        && let Some(outcome) = fetch.rescue().await
    {
        return outcome;
    }
    fetch.job.host.enter(MediaPhase::Reading);
    let mut is_cured = false;
    loop {
        let error = match fetch.attempt().await {
            End::Complete(file) => return MediaOutcome::Complete(file),
            End::Stopped => return MediaOutcome::Stopped,
            End::Again => continue,
            End::Failed(error) => error,
        };
        let has_cookies = !fetch.job.request.cookies.is_empty();
        if error.kind == MediaErrorKind::NeedsLogin && has_cookies && !fetch.with_cookies {
            fetch.with_cookies = true;
            fetch.job.host.needs_cookies();
            continue;
        }
        if error.kind == MediaErrorKind::Outdated && !is_cured {
            is_cured = true;
            let mut stop = fetch.job.stop.clone();
            let has_newer = tokio::select! {
                () = stopped(&mut stop) => return MediaOutcome::Stopped,
                has_newer = fetch.inner.installer.cure(&fetch.job.context, &fetch.kit) => has_newer,
            };
            if has_newer {
                fetch.kit = fetch.inner.programs.kit(&fetch.job.context.state).await;
                continue;
            }
        }
        return MediaOutcome::Failed(fetch.inner.explain(error, &fetch.kit, &fetch.way));
    }
}

pub async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stop| *stop).await;
}

/// What has to be there for the program not to be given up.
struct Watchdog {
    seen: Instant,
    /// The site wants a pause, and yt-dlp keeps it.
    sleeps_until: Option<Instant>,
    /// Of the files in the folder.
    signature: Vec<(OsString, u64, Option<SystemTime>)>,
}

impl Watchdog {
    fn new() -> Self {
        Self { seen: Instant::now(), sleeps_until: None, signature: Vec::new() }
    }

    fn hears(&mut self, line: &str) {
        self.seen = Instant::now();
        if let Some(pause) = announced_pause(line) {
            self.sleeps_until = Some(self.seen + pause.min(LONGEST_PAUSE));
        }
    }

    fn looks(&mut self, files: Vec<(OsString, u64, Option<SystemTime>)>) {
        if self.signature != files {
            (self.seen, self.signature) = (Instant::now(), files);
        }
    }

    fn silence(&self) -> Duration {
        let since = self.sleeps_until.map_or(self.seen, |until| until.max(self.seen));
        since.elapsed()
    }
}

/// "[download] Sleeping 5.00 seconds as required by the site ...". Titles may have lines of their own that
/// look like it, so the number can be anything.
fn announced_pause(line: &str) -> Option<Duration> {
    let (seconds, _) =
        line.strip_prefix("[download] Sleeping ")?.strip_suffix("...")?.split_once(" seconds ")?;
    Duration::try_from_secs_f64(seconds.parse().ok()?).ok()
}

/// Of a video that `--match-filters` leaves out. Its title is in there, too.
fn is_left_out(line: &str) -> bool {
    line.starts_with("[download] ") && line.contains("does not pass filter") && line.contains(", skipping")
}

fn patience_for(phase: MediaPhase, patience: &Patience) -> Duration {
    match phase {
        MediaPhase::Reading => patience.reading,
        MediaPhase::Downloading => patience.loading,
        MediaPhase::Processing(_) => patience.processing,
    }
}

impl Fetch {
    async fn attempt(&mut self) -> End {
        let cookies = self.with_cookies.then_some(self.job.request.cookies.as_slice());
        let desk = match Desk::new(&self.job.context.state, &self.job.url, cookies).await {
            Ok(desk) => desk,
            Err(error) => return End::Failed(cannot_start(&error)),
        };
        let mark = format!("LDM{}:", nonce());
        let mut speed_limit = self.job.speed_limit.clone();
        let limit = *speed_limit.borrow_and_update();
        let before: u64 = self.files().await.iter().map(|(_, length, _)| length).sum();
        self.progress.begin_with(before);
        if before == 0 {
            // Any formats will do.
            self.job.formats = None;
        }
        let call = arguments::download(
            &self.kit,
            &desk,
            &self.job.context,
            &Download {
                request: &self.job.request,
                folder: &self.job.folder,
                way: &self.way,
                mark: &mark,
                formats: self.job.formats.as_deref(),
                connections: self.job.connections,
                speed_limit: limit,
                is_fragmented: self.is_fragmented,
            },
        );
        let mut running = match call.start() {
            Ok(running) => running,
            Err(error) => return End::Failed(cannot_start(&error)),
        };
        let mut ticks = interval(TICK);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut watchdog = Watchdog::new();
        let mut phase = MediaPhase::Reading;
        let (mut file, mut complaint, mut is_skipped, mut has_begun) = (None, None, false, false);
        let mut stop = self.job.stop.clone();
        loop {
            let is_live = self.facts.as_ref().is_some_and(|facts| facts.is_live);
            tokio::select! {
                biased;
                () = stopped(&mut stop) => {
                    if is_live && self.job.host.keeps_recording() {
                        return self.finish_recording(running, &mark).await;
                    }
                    self.end(&mut running, self.job.host.keeps_recording()).await;
                    return End::Stopped;
                }
                event = running.next() => match event {
                    Event::Line(Line::Out(line)) => {
                        watchdog.hears(&line);
                        let Some((kind, content)) = line.strip_prefix(&mark).and_then(|rest| rest.split_at_checked(1)) else {
                            is_skipped |= !has_begun && is_left_out(&line);
                            continue;
                        };
                        match kind {
                            "I" => {
                                has_begun = true;
                                if !self.found(content) {
                                    self.end(&mut running, false).await;
                                    return self.start_over().await;
                                }
                            }
                            "P" => {
                                if phase != MediaPhase::Downloading {
                                    phase = MediaPhase::Downloading;
                                    self.job.host.enter(phase);
                                }
                                self.reported(content);
                            }
                            "W" => if let Some(next) = self.processing(content) && next != phase {
                                phase = next;
                                self.job.host.enter(phase);
                            },
                            "F" => file = serde_json::from_str::<String>(content).ok(),
                            _ => {}
                        }
                    }
                    Event::Line(Line::Error(line)) => {
                        watchdog.hears("");
                        if let Some(error) = line.strip_prefix("ERROR: ") {
                            complaint = Some(error.to_owned());
                        }
                    }
                    Event::Line(Line::Dropped) => watchdog.hears(""),
                    Event::Ended(status) => {
                        let is_fine = status.is_some_and(|status| status.success());
                        if let Some(file) = file.as_deref().and_then(|file| self.own_file(file)).filter(|_| is_fine) {
                            return End::Complete(file);
                        }
                        if is_live && let Some(outcome) = self.rescue().await {
                            return outcome.into();
                        }
                        return End::Failed(self.why(complaint, is_skipped, is_fine, has_begun, phase));
                    }
                },
                Ok(()) = speed_limit.changed(), if phase == MediaPhase::Downloading && !is_live => {
                    self.end(&mut running, true).await;
                    return End::Again;
                }
                _ = ticks.tick() => {
                    let files = self.files().await;
                    let length = files.iter().map(|(_, length, _)| length).sum();
                    watchdog.looks(files);
                    // FFmpeg fetches live streams, and says nothing that could be relied on.
                    if has_begun && length > before && !self.progress.has_reports() && !matches!(phase, MediaPhase::Processing(_)) {
                        if phase != MediaPhase::Downloading {
                            phase = MediaPhase::Downloading;
                            self.job.host.enter(phase);
                        }
                        self.progress.measure(length);
                        self.job.host.progress(self.progress.shown(1));
                    }
                    if watchdog.silence() > patience_for(phase, &self.inner.patience) {
                        if is_live {
                            return self.finish_recording(running, &mark).await;
                        }
                        self.end(&mut running, true).await;
                        return End::Failed(gave_up(phase));
                    }
                }
            }
        }
    }

    /// False if what is in the folder is of other formats.
    fn found(&mut self, content: &str) -> bool {
        let mut values = serde_json::Deserializer::from_str(content).into_iter::<serde_json::Value>();
        let mut next = || values.next().and_then(Result::ok).unwrap_or_default();
        let (whole, parts) = (next(), next());
        let page: Page = serde_json::from_value(whole.clone()).unwrap_or_default();
        let whole: Format = serde_json::from_value(whole).unwrap_or_default();
        let parts: Vec<Format> = serde_json::from_value(parts).unwrap_or_default();
        let request = &self.job.request;
        let is_mp3 = request.format == MediaFormat::Mp3;
        let facts = page.facts(&whole, &parts, request.format.has_picture(), is_mp3);
        let is_same = self.job.formats.as_ref().is_none_or(|known| *known == facts.formats);
        let pieces = if parts.is_empty() { vec![whole] } else { parts };
        self.is_fragmented = pieces.iter().any(Format::is_fragmented);
        let size = |format: &Format| format.size(page.duration()).filter(|_| !page.is_live());
        self.progress.expect(pieces.iter().map(|format| (format.format_id.clone(), size(format))).collect());
        self.job.formats = Some(facts.formats.clone());
        self.job.host.found(facts.clone());
        self.facts = Some(facts);
        is_same
    }

    fn reported(&mut self, content: &str) {
        #[derive(Default, serde::Deserialize)]
        #[serde(default)]
        struct Info {
            format_id: Option<String>,
        }
        let mut values = serde_json::Deserializer::from_str(content).into_iter::<serde_json::Value>();
        let mut next = || values.next().and_then(Result::ok).unwrap_or_default();
        let info: Info = serde_json::from_value(next()).unwrap_or_default();
        let report: Report = serde_json::from_value(next()).unwrap_or_default();
        let Some(format) = info.format_id else { return };
        self.progress.update(&format, &report);
        let connections = if self.is_fragmented { self.job.connections } else { 1 };
        self.job.host.progress(self.progress.shown(connections));
    }

    fn processing(&self, content: &str) -> Option<MediaPhase> {
        #[derive(Default, serde::Deserialize)]
        #[serde(default)]
        struct Step {
            status: String,
            postprocessor: String,
        }
        let step: Step = serde_json::from_str(content).ok()?;
        let note = match step.postprocessor.as_str() {
            "MoveFiles" => return None,
            "Merger" => JOINING,
            "ExtractAudio" if self.job.request.format == MediaFormat::Mp3 => CONVERTING,
            _ => FINISHING,
        };
        (step.status == "started").then_some(MediaPhase::Processing(note))
    }

    /// The path comes from yt-dlp, and only its last part matters.
    fn own_file(&self, path: &str) -> Option<PathBuf> {
        let name = Path::new(path).file_name()?.to_str()?;
        let is_expected = name.strip_prefix(NAME).is_some_and(|rest| rest.starts_with('.'));
        let file = self.job.folder.join(name);
        (is_expected && file.is_file()).then_some(file)
    }

    fn why(
        &self,
        complaint: Option<String>,
        is_skipped: bool,
        is_fine: bool,
        has_begun: bool,
        phase: MediaPhase,
    ) -> MediaError {
        if is_skipped {
            let message = match self.way.is_foreign_to_ffmpeg() {
                true => "live streams cannot be recorded through this kind of proxy",
                false => "live streams that need a login cannot be recorded",
            };
            return MediaError::new(MediaErrorKind::Refused, message);
        }
        let stage = match phase {
            MediaPhase::Reading if !has_begun => Stage::Page,
            MediaPhase::Reading | MediaPhase::Downloading => Stage::Data,
            MediaPhase::Processing(_) => Stage::Processing,
        };
        match complaint {
            Some(complaint) => judge(&complaint, stage),
            None if stage == Stage::Page && is_fine => {
                MediaError::new(MediaErrorKind::NoMedia, "there is no video on this page")
            }
            // Killed by the system for its memory, for example.
            None if stage == Stage::Page => {
                MediaError::new(MediaErrorKind::Transient, "yt-dlp has ended unexpectedly")
            }
            None => judge("", stage),
        }
    }

    /// Name, length and time of everything in the folder.
    async fn files(&self) -> Vec<(OsString, u64, Option<SystemTime>)> {
        let folder = self.job.folder.clone();
        spawn_blocking(move || list(&folder)).await.unwrap_or_default()
    }

    /// `gently` leaves the data in a state to go on from.
    async fn end(&self, running: &mut Running, gently: bool) {
        if gently && running.interrupt() && running.ends_within(self.inner.patience.ending).await {
            return;
        }
        running.kill();
        running.ends_within(self.inner.patience.ending).await;
    }

    async fn start_over(&mut self) -> End {
        let folder = self.job.folder.clone();
        let emptied = spawn_blocking(move || {
            fs::read_dir(&folder)?.flatten().try_for_each(|entry| fs::remove_file(entry.path()))
        });
        match emptied.await.unwrap_or_else(|error| Err(io::Error::other(error))) {
            Ok(()) => End::Again,
            Err(error) => End::Failed(cannot_write(&error)),
        }
    }

    /// The stream goes on, but somebody has had enough of it, or nothing comes any more.
    async fn finish_recording(&mut self, mut running: Running, mark: &str) -> End {
        if self.files().await.iter().all(|(_, length, _)| *length == 0) {
            self.end(&mut running, false).await;
            return End::Stopped;
        }
        self.job.host.enter(MediaPhase::Processing(RECORDING));
        if running.interrupt() {
            let mut watchdog = Watchdog::new();
            let mut ticks = interval(TICK);
            let mut file = None;
            loop {
                tokio::select! {
                    event = running.next() => match event {
                        Event::Line(Line::Out(line)) => {
                            watchdog.hears("");
                            if let Some(path) = line.strip_prefix(mark).and_then(|rest| rest.strip_prefix('F')) {
                                file = serde_json::from_str::<String>(path).ok();
                            }
                        }
                        Event::Line(_) => watchdog.hears(""),
                        Event::Ended(_) => break,
                    },
                    _ = ticks.tick() => {
                        watchdog.looks(self.files().await);
                        if watchdog.silence() > self.inner.patience.processing {
                            break;
                        }
                    }
                }
            }
            if let Some(file) = file.and_then(|file| self.own_file(&file)) {
                return End::Complete(file);
            }
        }
        running.kill();
        running.ends_within(self.inner.patience.ending).await;
        drop(running);
        match self.rescue().await {
            Some(outcome) => outcome.into(),
            None => End::Stopped,
        }
    }

    /// Makes a file of a recording that was cut off. `None` if there is nothing of it.
    async fn rescue(&mut self) -> Option<MediaOutcome> {
        let is_data = |name: &str| {
            name.starts_with("media.")
                && !name.ends_with(".ytdl")
                && !name.contains("-Frag")
                && !name.starts_with(REPAIRED)
        };
        let files = self.files().await;
        let files =
            files.into_iter().filter_map(|(name, length, _)| Some((name.into_string().ok()?, length)));
        let (name, _) =
            files.filter(|(name, length)| is_data(name) && *length > 0).max_by_key(|(_, length)| *length)?;
        self.job.host.enter(MediaPhase::Processing(RECORDING));
        let source = self.job.folder.join(name);
        let Some(ffmpeg) = &self.kit.ffmpeg else { return Some(self.as_it_is(source).await) };
        for extension in ["mp4", "mkv"] {
            let target = self.job.folder.join(format!("{REPAIRED}.{extension}"));
            let mut arguments: Vec<OsString> =
                ["-y", "-nostdin", "-v", "error", "-fflags", "+genpts", "-i"].map(OsString::from).into();
            arguments.push(source.clone().into());
            arguments.extend(["-map", "0:v?", "-map", "0:a?", "-c", "copy"].map(OsString::from));
            arguments.push(target.clone().into());
            let call = Call {
                folder: None,
                program: ffmpeg.path.clone(),
                arguments,
                environment: self
                    .kit
                    .environment
                    .iter()
                    .map(|(name, value)| (name.clone(), Some(value.clone())))
                    .collect(),
                longest_line: 4096,
            };
            if self.runs(&call).await && fs::metadata(&target).is_ok_and(|file| file.len() > 0) {
                return Some(MediaOutcome::Complete(target));
            }
            if *self.job.stop.borrow() && !self.job.host.keeps_recording() {
                return Some(MediaOutcome::Stopped);
            }
        }
        Some(self.as_it_is(source).await)
    }

    async fn runs(&self, call: &Call) -> bool {
        let Ok(mut running) = call.start() else { return false };
        let mut watchdog = Watchdog::new();
        let mut ticks = interval(TICK);
        loop {
            tokio::select! {
                event = running.next() => match event {
                    Event::Ended(status) => return status.is_some_and(|status| status.success()),
                    Event::Line(_) => watchdog.hears(""),
                },
                _ = ticks.tick() => {
                    watchdog.looks(self.files().await);
                    let is_unwanted = *self.job.stop.borrow() && !self.job.host.keeps_recording();
                    if is_unwanted || watchdog.silence() > self.inner.patience.processing {
                        return false;
                    }
                }
            }
        }
    }

    /// Streams can be played from the middle, so even a raw one is worth something.
    async fn as_it_is(&self, source: PathBuf) -> MediaOutcome {
        let target = self.job.folder.join(format!("{REPAIRED}.ts"));
        let (from, to) = (source, target.clone());
        match spawn_blocking(move || fs::rename(from, to)).await {
            Ok(Ok(())) => MediaOutcome::Complete(target),
            _ => MediaOutcome::Failed(gave_up(MediaPhase::Processing(RECORDING))),
        }
    }
}

impl From<MediaOutcome> for End {
    fn from(outcome: MediaOutcome) -> Self {
        match outcome {
            MediaOutcome::Complete(file) => Self::Complete(file),
            MediaOutcome::Stopped => Self::Stopped,
            MediaOutcome::Failed(error) => Self::Failed(error),
        }
    }
}

fn list(folder: &Path) -> Vec<(OsString, u64, Option<SystemTime>)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<_> = entries
        .filter_map(|entry| {
            // The entry itself may be older than the file on Windows.
            let metadata = fs::symlink_metadata(entry.path()).ok()?;
            Some((entry.file_name(), metadata.len(), metadata.modified().ok()))
        })
        .collect();
    files.sort();
    files
}

fn gave_up(phase: MediaPhase) -> MediaError {
    match phase {
        MediaPhase::Reading => {
            MediaError::new(MediaErrorKind::Transient, "yt-dlp has not found anything for minutes")
        }
        MediaPhase::Downloading => MediaError::new(MediaErrorKind::Transient, "the site stopped sending"),
        MediaPhase::Processing(_) => {
            MediaError::new(MediaErrorKind::Processing, "FFmpeg could not make a file of picture and sound")
        }
    }
}

pub fn cannot_start(error: &io::Error) -> MediaError {
    match error.kind() {
        io::ErrorKind::StorageFull => cannot_write(error),
        _ => MediaError::new(MediaErrorKind::Refused, format!("yt-dlp cannot be started: {error}")),
    }
}

fn cannot_write(error: &io::Error) -> MediaError {
    MediaError::new(MediaErrorKind::Disk, ldm_engine::files::disk_error(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_that_somebody_announces() {
        let pause = |line: &str| announced_pause(line).map(|pause| pause.as_millis());
        assert_eq!(pause("[download] Sleeping 5.00 seconds ..."), Some(5000));
        assert_eq!(pause("[download] Sleeping 1.50 seconds as required by the site ..."), Some(1500));
        for title in ["nan", "NaN", "inf", "-inf", "-1", "1e400", "", "a", "5 6"] {
            assert_eq!(pause(&format!("[download] Sleeping {title} seconds ...")), None, "{title}");
        }
        assert_eq!(pause("[download] Sleeping nan seconds"), None);
        // Nobody waits for ever, whatever a title says.
        let mut watchdog = Watchdog::new();
        for longest in ["1e19", "99999999999.00", "3601"] {
            watchdog.hears(&format!("[download] Sleeping {longest} seconds ..."));
            let until = watchdog.sleeps_until.unwrap();
            assert!(until - watchdog.seen <= LONGEST_PAUSE, "{longest}");
        }
    }

    #[test]
    fn what_only_looks_like_a_message() {
        assert!(is_left_out("[download] A stream does not pass filter (!is_live), skipping .."));
        assert!(!is_left_out("My film does not pass filter (yet), skipping .."));
        assert!(!is_left_out("[download] Destination: does not pass filter.mp4"));
    }
}
