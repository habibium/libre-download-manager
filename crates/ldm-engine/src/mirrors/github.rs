//! Release files of GitHub: their checksums, and which addresses belong to them.

use std::collections::VecDeque;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;
use url::Url;

use super::fetch::Fetcher;
use crate::checksum::Checksum;
use crate::filename::percent_decode;

/// Releases can have a thousand files, at about 2 kB each.
const MAX_ANSWER: usize = 4 * 1024 * 1024;
/// GitHub allows 60 questions an hour, so remember the answers.
const REMEMBERED: usize = 32;
/// Files of a release can be replaced.
const LIFETIME: Duration = Duration::from_secs(3600);
const DEFAULT_PAUSE: Duration = Duration::from_secs(600);
const SHORT_PAUSE: Duration = Duration::from_secs(60);
const LONGEST_PAUSE: Duration = Duration::from_secs(3600);

/// A file that somebody has attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReleaseFile {
    /// Without anything after the path.
    pub url: String,
    api_url: String,
    name: String,
}

impl ReleaseFile {
    pub fn of(url: &str) -> Option<Self> {
        let url = Url::parse(url).ok()?;
        let is_plain = url.scheme() == "https"
            && url.host_str() == Some("github.com")
            && url.port().is_none()
            && url.username().is_empty()
            && url.query().is_none();
        let path: Vec<&str> = url.path_segments().filter(|_| is_plain)?.collect();
        let [owner, repository, "releases", "download", tag @ .., name] = path.as_slice() else {
            return None;
        };
        if tag.is_empty() || [owner, repository, name].iter().any(|part| part.is_empty()) {
            return None;
        }
        let tag = tag.join("%2F");
        Some(Self {
            url: format!("https://github.com{}", url.path()),
            api_url: format!("https://api.github.com/repos/{owner}/{repository}/releases/tags/{tag}"),
            name: percent_decode(name),
        })
    }
}

#[derive(Deserialize)]
struct Release {
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
struct Asset {
    name: String,
    size: u64,
    /// Missing for files from before June 2025.
    digest: Option<String>,
}

/// What the API has said so far. Shared by all downloads.
#[derive(Default)]
pub(crate) struct GitHub {
    // Held during a request, so that nobody asks the same at the same time.
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Releases that do not exist, or not for everybody, have no files.
    releases: VecDeque<(String, Instant, Vec<Asset>)>,
    silent_until: Option<Instant>,
}

/// Fit for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoChecksum {
    Unpublished,
    Refused,
}

impl GitHub {
    pub async fn checksum(
        &self,
        file: &ReleaseFile,
        size: u64,
        fetcher: &Fetcher,
    ) -> Result<Checksum, NoChecksum> {
        let mut state = self.state.lock().await;
        state.releases.retain(|(_, since, _)| since.elapsed() < LIFETIME);
        if !state.releases.iter().any(|(url, ..)| *url == file.api_url) {
            if state.silent_until.is_some_and(|until| Instant::now() < until) {
                return Err(NoChecksum::Refused);
            }
            let assets = match ask(&file.api_url, fetcher).await {
                Ok((assets, pause)) => {
                    state.silent_until = pause.map(|pause| Instant::now() + pause);
                    assets
                }
                Err(pause) => {
                    state.silent_until = Some(Instant::now() + pause);
                    return Err(NoChecksum::Refused);
                }
            };
            state.releases.truncate(REMEMBERED - 1);
            state.releases.push_front((file.api_url.clone(), Instant::now(), assets));
        }
        let assets = state.releases.iter().find(|(url, ..)| *url == file.api_url).map(|(.., assets)| assets);
        let asset = assets.into_iter().flatten().find(|asset| asset.name == file.name && asset.size == size);
        asset.and_then(|asset| Checksum::parse(asset.digest.as_deref()?).ok()).ok_or(NoChecksum::Unpublished)
    }

    /// The file does not match any more, so it may have been replaced.
    pub async fn forget(&self, file: &ReleaseFile) {
        self.state.lock().await.releases.retain(|(url, ..)| *url != file.api_url);
    }
}

/// The files of a release and how long to be silent after that, or just the latter.
async fn ask(url: &str, fetcher: &Fetcher) -> Result<(Vec<Asset>, Option<Duration>), Duration> {
    let headers = [("Accept", "application/vnd.github+json"), ("X-GitHub-Api-Version", "2022-11-28")];
    // No stranger has chosen this address, so also a proxy that looks up names itself may be asked for it.
    let fetcher = Fetcher { public_only: false, ..fetcher.clone() };
    let answer = fetcher.fetch(url, &headers, MAX_ANSWER).await.map_err(|_| SHORT_PAUSE)?;
    let number = |name| answer.header(name).and_then(|value| value.trim().parse::<u64>().ok());
    let until_reset = number("retry-after").map(Duration::from_secs).or_else(|| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Some(Duration::from_secs(number("x-ratelimit-reset")?).saturating_sub(now))
    });
    let pause = until_reset.unwrap_or(DEFAULT_PAUSE).clamp(SHORT_PAUSE, LONGEST_PAUSE);
    match answer.status {
        200 => {
            let release: Release = serde_json::from_slice(&answer.body).map_err(|_| SHORT_PAUSE)?;
            Ok((release.assets, (number("x-ratelimit-remaining") == Some(0)).then_some(pause)))
        }
        404 => Ok((Vec::new(), None)),
        403 | 429 => Err(pause),
        _ => Err(SHORT_PAUSE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_files() {
        let file = ReleaseFile::of("https://github.com/o/r/releases/download/v1.0/a%2Bb.zip#x").unwrap();
        assert_eq!(file.url, "https://github.com/o/r/releases/download/v1.0/a%2Bb.zip");
        assert_eq!(file.api_url, "https://api.github.com/repos/o/r/releases/tags/v1.0");
        assert_eq!(file.name, "a+b.zip");
        let file = ReleaseFile::of("https://github.com/o/r/releases/download/lib/v1/a").unwrap();
        assert_eq!(file.api_url, "https://api.github.com/repos/o/r/releases/tags/lib%2Fv1");
    }

    #[test]
    fn everything_else_stays_away_from_proxies() {
        for url in [
            "https://github.com/o/r/archive/refs/tags/v1.zip",
            "https://github.com/o/r/releases/latest/download/a.zip",
            "https://github.com/o/r/releases/download/a.zip",
            "https://github.com/o/r/releases/download/v1/",
            "https://github.com/o/r/releases/download/v1/a.zip?token=x",
            "https://user:key@github.com/o/r/releases/download/v1/a.zip",
            "http://github.com/o/r/releases/download/v1/a.zip",
            "https://raw.githubusercontent.com/o/r/main/a",
            "https://github.com.example/o/r/releases/download/v1/a.zip",
            "https://github.com:8443/o/r/releases/download/v1/a.zip",
        ] {
            assert_eq!(ReleaseFile::of(url), None, "{url}");
        }
    }
}
