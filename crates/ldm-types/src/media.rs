//! Videos and sound on web pages. The engine leaves them to yt-dlp.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaFormat {
    /// The best picture and sound, in the kind of file that holds them.
    #[default]
    Best,
    /// MP4 with H.264 and AAC, as far as the site has them. Plays on televisions and old devices.
    Compatible,
    /// Only the sound, as the site has it.
    Audio,
    /// Only the sound, converted to MP3.
    Mp3,
}

impl MediaFormat {
    pub fn has_picture(self) -> bool {
        matches!(self, Self::Best | Self::Compatible)
    }
}

/// Makes a page a video instead of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaRequest {
    pub format: MediaFormat,
    /// Lines of the picture, such as 1080: the best that has no more. Without it, the best of all.
    pub max_height: Option<u32>,
    /// Languages, such as `en`. Those that the site has are put into the file.
    pub subtitles: Vec<String>,
    /// Used only if the site refuses without them. Never sent to other sites.
    pub cookies: Vec<Cookie>,
}

/// As the browser has it. `Debug` hides the value; keep it that way.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cookie {
    /// With a dot in front if it also counts for the names below.
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    pub secure: bool,
    /// Unix seconds; missing if it ends with the browser.
    pub expires: Option<u64>,
}

impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cookie")
            .field("domain", &self.domain)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// What a page offers, before anything is fetched.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaPreview {
    /// To add it with. Not always the address that was asked about.
    pub url: String,
    pub title: String,
    /// Who made it, or the channel. May be empty.
    pub author: String,
    /// Such as "YouTube".
    pub site: String,
    /// Seconds.
    pub duration: Option<u64>,
    /// Still running, so nobody knows how long it gets.
    pub is_live: bool,
    /// JPEG, PNG or WebP in Base64, at most 512 KB.
    pub thumbnail: Option<String>,
    /// The best first, one for each height. Empty if there is only sound.
    pub qualities: Vec<MediaQuality>,
    /// Of the sound alone, as far as it is known.
    pub audio_size: Option<u64>,
    pub subtitles: Vec<Subtitle>,
    /// Of a playlist or channel, at most 1000. Then the fields above describe the list, and each entry
    /// becomes a download of its own.
    pub entries: Vec<MediaEntry>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaQuality {
    /// Of the shorter side, so that a tall video of a phone has 1080 as well. `0` if the site does not tell,
    /// and then it is the only one.
    pub height: u32,
    /// Pictures per second.
    pub fps: u32,
    pub is_hdr: bool,
    /// Picture and sound together, often only estimated.
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Subtitle {
    /// For [`MediaRequest::subtitles`].
    pub language: String,
    pub name: String,
    /// Written by a program.
    pub is_automatic: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaEntry {
    pub url: String,
    pub title: String,
    pub duration: Option<u64>,
}

/// In [`crate::DownloadDetails`]. Empty until yt-dlp has read the page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaDetails {
    pub title: String,
    pub author: String,
    pub site: String,
    pub duration: Option<u64>,
    /// What was chosen, such as "1080p60 · VP9 · Opus".
    pub quality: String,
}

/// The programs that fetch videos.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaTools {
    /// False where a program cannot start others, as on the iPhone. Then nothing here works.
    pub is_supported: bool,
    /// All that is required is there.
    pub is_ready: bool,
    pub tools: Vec<MediaTool>,
    /// What installing or updating would fetch, in bytes; `0` if everything is there and recent.
    pub download_size: u64,
    /// From 0 to 1 while that is running.
    pub progress: Option<f64>,
    /// Why the last attempt failed. Fit for the user.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaTool {
    /// Such as "yt-dlp".
    pub name: String,
    /// What it is for, in a few words.
    pub purpose: String,
    pub is_required: bool,
    pub origin: ToolOrigin,
    pub version: Option<String>,
    pub path: Option<PathBuf>,
    /// Such as "Too old for most sites".
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOrigin {
    #[default]
    Missing,
    /// Installed by the user or the system.
    System,
    /// Fetched by the engine into its own folder.
    Own,
    /// Part of the app.
    Bundled,
}

/// How videos are fetched if a request does not say it, and how the tools are kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaSettings {
    pub format: MediaFormat,
    pub max_height: Option<u32>,
    pub subtitles: Vec<String>,
    /// Keep the programs that the engine has fetched itself up to date.
    pub update_tools: bool,
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self { format: MediaFormat::Best, max_height: None, subtitles: Vec::new(), update_tools: true }
    }
}
