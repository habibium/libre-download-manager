//! When downloads run, where they go, and what happens around them.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Hours of the week in local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimeWindow {
    pub is_on: bool,
    /// Bit 0 is Monday, bit 6 Sunday. A window over midnight belongs to the day on which it begins.
    pub days: u8,
    /// Minutes since midnight, below 1440. The same twice means the whole day.
    pub from: u16,
    pub to: u16,
}

impl TimeWindow {
    pub const EVERY_DAY: u8 = 0b111_1111;
}

impl Default for TimeWindow {
    fn default() -> Self {
        Self { is_on: false, days: Self::EVERY_DAY, from: 60, to: 7 * 60 }
    }
}

/// Files of one kind.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Category {
    /// Stays the same when the name changes. Clients have symbols for those of [`Category::defaults`].
    pub id: String,
    pub name: String,
    /// Below the download folder, or anywhere if absolute. Used with `Settings::sort_into_folders`.
    pub folder: String,
    /// In lower case and without a dot. The first category that has one of a file gets it.
    pub extensions: Vec<String>,
}

impl Category {
    pub fn holds(&self, filename: &str) -> bool {
        let extension = filename.rsplit_once('.').map(|(_, extension)| extension.to_lowercase());
        extension.is_some_and(|extension| self.extensions.contains(&extension))
    }

    pub fn defaults() -> Vec<Self> {
        let category = |id: &str, name: &str, extensions: &str| Self {
            id: id.into(),
            name: name.into(),
            folder: name.into(),
            extensions: extensions.split(' ').map(str::to_owned).collect(),
        };
        vec![
            category("video", "Videos", "mp4 mkv webm mov avi m4v wmv flv ts m2ts mpg mpeg ogv 3gp"),
            category("music", "Music", "mp3 m4a flac ogg opus wav aac wma aiff aif mka m4b"),
            category("picture", "Pictures", "jpg jpeg png gif webp avif heic svg tif tiff bmp psd raw"),
            category(
                "document",
                "Documents",
                "pdf epub mobi azw3 djvu doc docx odt rtf txt md csv xls xlsx ods ppt pptx odp",
            ),
            category(
                "program",
                "Programs",
                "exe msi msix dmg pkg deb rpm apk appimage flatpak flatpakref snap jar run",
            ),
            category("archive", "Archives", "zip rar 7z tar gz tgz bz2 xz txz zst lz4 cab iso img"),
        ]
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    /// What the system or the environment says.
    #[default]
    System,
    None,
    /// `ProxySettings::url`
    Manual,
}

/// `Debug` hides the address, because it may hold a password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxySettings {
    pub mode: ProxyMode,
    /// `http://`, `https://`, `socks5://` or `socks5h://`, with a name and password if it wants them.
    pub url: String,
    /// Reached directly: names, with those below them, or addresses. `<local>` stands for the network
    /// around this computer.
    pub bypass: Vec<String>,
}

impl ProxySettings {
    pub const LOCAL: &str = "<local>";
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self { mode: ProxyMode::System, url: String::new(), bypass: vec![Self::LOCAL.to_owned()] }
    }
}

impl fmt::Debug for ProxySettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxySettings").field("mode", &self.mode).finish_non_exhaustive()
    }
}

/// A name and password for a site. The password stays in the engine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Login {
    /// Such as `files.example.org`, with a port if it is not the usual one.
    pub host: String,
    pub username: String,
}

/// What the computer does once nothing is left to do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhenDone {
    #[default]
    Nothing,
    Sleep,
    ShutDown,
}

/// What holds for all downloads right now. Not saved.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineStatus {
    /// Unix seconds until which downloads wait because of `Settings::download_hours`.
    pub waits_until: Option<u64>,
    /// `Settings::slow_limit` is in force, by the clock or by hand.
    pub is_slow: bool,
    /// Counts once, and is forgotten when the engine ends.
    pub when_done: WhenDone,
    /// Everything is done, and it happens at this time (Unix seconds) unless somebody takes it back.
    pub when_done_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueueMove {
    First,
    Earlier,
    Later,
    Last,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    #[default]
    File,
    /// A magnet link or a `.torrent` file.
    Torrent,
    /// A page of a site with videos, for [`crate::MediaRequest`].
    Media,
    /// Probably a web page and not a file.
    Page,
}

/// Found in a text or on a page. Judged by its address alone; nobody was asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    pub url: String,
    pub kind: LinkKind,
    /// As far as the address tells.
    pub filename: Option<String>,
    /// [`Category::id`]
    pub category: Option<String>,
    /// What the page shows for it. May be empty.
    pub label: String,
}

/// Everything that a web page leads to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageLinks {
    pub title: String,
    /// In the order of the page, each once, at most 10,000.
    pub links: Vec<Link>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_by_the_end_of_the_name() {
        let of = |name: &str| {
            let mut categories = Category::defaults().into_iter();
            categories.find(|category| category.holds(name)).map(|category| category.id)
        };
        assert_eq!(of("Holiday.MP4").as_deref(), Some("video"));
        assert_eq!(of("backup.tar.gz").as_deref(), Some("archive"));
        assert_eq!(of("mp4"), None);
        assert_eq!(of("readme"), None);
    }
}
