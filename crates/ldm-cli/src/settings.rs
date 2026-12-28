//! The settings as words: `ldm settings` and the full screen show and change them the same way.

use ldm_ipc::types::{Category, MediaFormat, ProxyMode, ProxySettings, Settings, SettingsPatch, format};
use serde_json::{Value, json};

use crate::calendar;
use crate::output::clean;
use crate::report::limit_text;
use crate::secret;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    DownloadDir,
    SortIntoFolders,
    StartAtLogin,
    MaxConcurrent,
    Connections,
    MaxRetries,
    KeepAwake,
    Unpack,
    DeleteUnpacked,
    RunAfter,
    SpeedLimit,
    SlowMode,
    SlowLimit,
    SlowHours,
    DownloadHours,
    VideoQuality,
    VideoFormat,
    VideoSubtitles,
    VideoUpdates,
    Proxy,
    NoProxy,
    Mirrors,
    GithubProxies,
    UploadLimit,
    SeedRatio,
    TorrentPort,
    TorrentUpnp,
    ExtraTrackers,
    TrackerLists,
}

pub enum Takes {
    Switch,
    /// One of these words.
    Choice(&'static [&'static str]),
    Text,
}

/// Groups and order as in every app.
pub const GROUPS: [(&str, &[Key]); 6] = [
    ("General", &[Key::DownloadDir, Key::SortIntoFolders, Key::StartAtLogin]),
    (
        "Downloads",
        &[
            Key::MaxConcurrent,
            Key::Connections,
            Key::MaxRetries,
            Key::KeepAwake,
            Key::Unpack,
            Key::DeleteUnpacked,
            Key::RunAfter,
        ],
    ),
    (
        "Speed and times",
        &[Key::SpeedLimit, Key::SlowMode, Key::SlowLimit, Key::SlowHours, Key::DownloadHours],
    ),
    ("Videos", &[Key::VideoQuality, Key::VideoFormat, Key::VideoSubtitles, Key::VideoUpdates]),
    ("Network", &[Key::Proxy, Key::NoProxy, Key::Mirrors, Key::GithubProxies]),
    (
        "Torrents",
        &[
            Key::UploadLimit,
            Key::SeedRatio,
            Key::TorrentPort,
            Key::TorrentUpnp,
            Key::ExtraTrackers,
            Key::TrackerLists,
        ],
    ),
];

/// For `<local>`, whose brackets every shell would take for its own.
const LOCAL: &str = "local";

const FORMATS: [(&str, MediaFormat); 4] = [
    ("best", MediaFormat::Best),
    ("compatible", MediaFormat::Compatible),
    ("audio", MediaFormat::Audio),
    ("mp3", MediaFormat::Mp3),
];

impl Key {
    pub fn all() -> impl Iterator<Item = Self> {
        GROUPS.iter().flat_map(|(_, keys)| keys.iter().copied())
    }

    /// The command calls it so, and the full screen calls it like all apps.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::DownloadDir => ("download-dir", "Folder"),
            Self::SortIntoFolders => ("sort-into-folders", "Sort into folders by category"),
            Self::StartAtLogin => ("start-at-login", "Start at login"),
            Self::MaxConcurrent => ("max-concurrent", "Simultaneous downloads"),
            Self::Connections => ("connections", "Connections per download"),
            Self::MaxRetries => ("max-retries", "Attempts"),
            Self::KeepAwake => ("keep-awake", "Keep the computer awake"),
            Self::Unpack => ("unpack", "Unpack archives"),
            Self::DeleteUnpacked => ("delete-unpacked", "Delete unpacked archives"),
            Self::RunAfter => ("run-after", "Run after each download"),
            Self::SpeedLimit => ("speed-limit", "Speed limit"),
            Self::SlowMode => ("slow-mode", "Slow mode"),
            Self::SlowLimit => ("slow-limit", "Limit of the slow mode"),
            Self::SlowHours => ("slow-hours", "Hours of the slow mode"),
            Self::DownloadHours => ("download-hours", "Hours for downloads"),
            Self::VideoQuality => ("video-quality", "Quality"),
            Self::VideoFormat => ("video-format", "Format"),
            Self::VideoSubtitles => ("video-subtitles", "Subtitles"),
            Self::VideoUpdates => ("video-updates", "Keep the programs up to date"),
            Self::Proxy => ("proxy", "Proxy"),
            Self::NoProxy => ("no-proxy", "Reached without it"),
            Self::Mirrors => ("mirrors", "Use mirrors"),
            Self::GithubProxies => ("github-proxies", "Proxies for GitHub"),
            Self::UploadLimit => ("upload-limit", "Limit for sending"),
            Self::SeedRatio => ("seed-ratio", "Send until"),
            Self::TorrentPort => ("torrent-port", "Port"),
            Self::TorrentUpnp => ("torrent-upnp", "Open the port in the router"),
            Self::ExtraTrackers => ("extra-trackers", "Use more trackers"),
            Self::TrackerLists => ("tracker-lists", "Lists of trackers"),
        }
    }

    pub fn name(self) -> &'static str {
        self.names().0
    }

    pub fn label(self) -> &'static str {
        self.names().1
    }

    /// What it does and what it can be.
    pub fn help(self) -> &'static str {
        match self {
            Self::DownloadDir => "Where downloads go",
            Self::SortIntoFolders => "Videos, music and so on get folders of their own; see 'ldm category'",
            Self::StartAtLogin => "Unfinished and planned downloads go on when you log in",
            Self::MaxConcurrent => "1 to 20 downloads at the same time",
            Self::Connections => "1 to 32 for each download",
            Self::MaxRetries => "Attempts without any progress before a download fails",
            Self::KeepAwake => "The computer does not go to sleep while something is loading",
            Self::Unpack => "Finished archives go into a folder next to them",
            Self::DeleteUnpacked => "The archive is deleted once everything is unpacked",
            Self::RunAfter => "A program, such as 'clamscan {file}', or none",
            Self::SpeedLimit => "Such as 500k or 1.5M, or unlimited",
            Self::SlowMode => "The lower limit right now; the same as 'ldm slow'",
            Self::SlowLimit => "Such as 500k",
            Self::SlowHours => "When the lower limit holds by itself, such as 'mon-fri 09:00-17:00', or off",
            Self::DownloadHours => "Downloads wait outside of them, such as 01:00-07:00, or off",
            Self::VideoQuality => "best, or at most so many lines, such as 1080",
            Self::VideoFormat => "best, compatible (plays everywhere), audio or mp3",
            Self::VideoSubtitles => "Languages such as en,bn, or none",
            Self::VideoUpdates => "Sites change all the time, and only a recent yt-dlp knows them",
            Self::Proxy => "system, none or an address such as socks5h://127.0.0.1:1080",
            Self::NoProxy => {
                "Names and addresses that are reached directly. 'local' stands for the network around this \
                 computer; without it, even the router is reached through the proxy"
            }
            Self::Mirrors => "Parts of a file also come from other servers that have it",
            Self::GithubProxies => "Addresses with a comma between them, or none",
            Self::UploadLimit => "How fast torrents may be sent, such as 500k, or unlimited",
            Self::SeedRatio => "How much of its size a torrent is sent, such as 150%",
            Self::TorrentPort => "A number, or any",
            Self::TorrentUpnp => "Others can then reach this computer",
            Self::ExtraTrackers => "Public torrents find more users",
            Self::TrackerLists => "Addresses with a comma between them, or none",
        }
    }

    pub fn takes(self) -> Takes {
        match self {
            Self::SortIntoFolders
            | Self::StartAtLogin
            | Self::KeepAwake
            | Self::Unpack
            | Self::DeleteUnpacked
            | Self::SlowMode
            | Self::VideoUpdates
            | Self::Mirrors
            | Self::TorrentUpnp
            | Self::ExtraTrackers => Takes::Switch,
            Self::VideoQuality => Takes::Choice(&["best", "2160", "1440", "1080", "720", "480", "360"]),
            Self::VideoFormat => Takes::Choice(&["best", "compatible", "audio", "mp3"]),
            _ => Takes::Text,
        }
    }

    pub fn parse(name: &str) -> Result<Self, String> {
        let name = match name.replace('_', "-").as_str() {
            "use-mirrors" => "mirrors".to_owned(),
            "upnp" => "torrent-upnp".to_owned(),
            name => name.to_owned(),
        };
        Self::all()
            .find(|key| key.name() == name)
            .ok_or_else(|| format!("unknown setting '{name}'. 'ldm settings --help' lists them"))
    }

    /// [`Key::patch`] takes it back.
    pub fn text(self, settings: &Settings) -> String {
        let switch = |on: bool| if on { "on" } else { "off" }.to_owned();
        let list = |items: &[String]| if items.is_empty() { "none".into() } else { clean(&items.join(",")) };
        match self {
            Self::DownloadDir => clean(&settings.download_dir.to_string_lossy()),
            Self::SortIntoFolders => switch(settings.sort_into_folders),
            Self::StartAtLogin => switch(settings.start_at_login),
            Self::MaxConcurrent => settings.max_concurrent.to_string(),
            Self::Connections => settings.connections.to_string(),
            Self::MaxRetries => settings.max_retries.to_string(),
            Self::KeepAwake => switch(settings.keep_awake),
            Self::Unpack => switch(settings.unpack),
            Self::DeleteUnpacked => switch(settings.delete_unpacked),
            Self::RunAfter if settings.run_after.is_empty() => "none".into(),
            Self::RunAfter => {
                clean(&settings.run_after.iter().map(|word| quote(word)).collect::<Vec<_>>().join(" "))
            }
            Self::SpeedLimit => limit_text(settings.speed_limit),
            Self::SlowMode => switch(settings.slow_now),
            Self::SlowLimit => limit_text(settings.slow_limit),
            Self::SlowHours => calendar::window_text(&settings.slow_hours),
            Self::DownloadHours => calendar::window_text(&settings.download_hours),
            Self::VideoQuality => settings.media.max_height.map_or("best".into(), |lines| lines.to_string()),
            Self::VideoFormat => {
                let known = FORMATS.iter().find(|(_, format)| *format == settings.media.format);
                known.map_or("best", |(name, _)| name).into()
            }
            Self::VideoSubtitles => list(&settings.media.subtitles),
            Self::VideoUpdates => switch(settings.media.update_tools),
            Self::Proxy => match settings.proxy.mode {
                ProxyMode::System => "system".into(),
                ProxyMode::None => "none".into(),
                ProxyMode::Manual => clean(&secret::mask(&settings.proxy.url)),
            },
            Self::NoProxy => {
                let word = |entry: &String| match entry.as_str() {
                    ProxySettings::LOCAL => LOCAL.to_owned(),
                    entry => entry.to_owned(),
                };
                list(&settings.proxy.bypass.iter().map(word).collect::<Vec<_>>())
            }
            Self::Mirrors => switch(settings.use_mirrors),
            Self::GithubProxies => list(&settings.github_proxies),
            Self::UploadLimit => limit_text(settings.upload_limit),
            Self::SeedRatio => format!("{}%", settings.seed_ratio),
            Self::TorrentPort if settings.torrent_port == 0 => "any".into(),
            Self::TorrentPort => settings.torrent_port.to_string(),
            Self::TorrentUpnp => switch(settings.torrent_upnp),
            Self::ExtraTrackers => switch(settings.extra_trackers),
            Self::TrackerLists => list(&settings.tracker_lists),
        }
    }

    /// `current` for settings that share a field with others. A folder is taken as is; the caller resolves
    /// relative paths.
    pub fn patch(self, value: &str, current: &Settings) -> Result<SettingsPatch, String> {
        let value = value.trim();
        if value == "default" && self != Self::DownloadDir {
            return self.patch(&self.text(&Settings::default()), current);
        }
        let mut patch = SettingsPatch::default();
        let media = current.media.clone();
        let proxy = current.proxy.clone();
        match self {
            Self::DownloadDir if value.is_empty() => return Err("Type the name of a folder".into()),
            Self::DownloadDir => patch.download_dir = Some(value.into()),
            Self::SortIntoFolders => patch.sort_into_folders = Some(switch(value)?),
            Self::StartAtLogin => patch.start_at_login = Some(switch(value)?),
            Self::MaxConcurrent => patch.max_concurrent = Some(number(value)?),
            Self::Connections => patch.connections = Some(number(value)?),
            Self::MaxRetries => patch.max_retries = Some(number(value)?),
            Self::KeepAwake => patch.keep_awake = Some(switch(value)?),
            Self::Unpack => patch.unpack = Some(switch(value)?),
            Self::DeleteUnpacked => patch.delete_unpacked = Some(switch(value)?),
            Self::RunAfter if is_nothing(value) => patch.run_after = Some(Vec::new()),
            Self::RunAfter => patch.run_after = Some(words(value)?),
            Self::SpeedLimit => patch.speed_limit = Some(speed(value)?),
            Self::SlowMode => patch.slow_now = Some(switch(value)?),
            Self::SlowLimit => match speed(value)? {
                0 => return Err("The slow mode needs a limit, such as 500k".into()),
                limit => patch.slow_limit = Some(limit),
            },
            Self::SlowHours => patch.slow_hours = Some(calendar::parse_window(value, current.slow_hours)?),
            Self::DownloadHours => {
                patch.download_hours = Some(calendar::parse_window(value, current.download_hours)?);
            }
            Self::VideoQuality => {
                patch.media = Some(ldm_ipc::types::MediaSettings { max_height: quality(value)?, ..media });
            }
            Self::VideoFormat => {
                let known = FORMATS.iter().find(|(name, _)| *name == value.to_ascii_lowercase());
                let (_, format) = known.ok_or_else(|| {
                    format!("'{value}' is not a format. Use best, compatible, audio or mp3")
                })?;
                patch.media = Some(ldm_ipc::types::MediaSettings { format: *format, ..media });
            }
            Self::VideoSubtitles => {
                patch.media = Some(ldm_ipc::types::MediaSettings { subtitles: languages(value)?, ..media });
            }
            Self::VideoUpdates => {
                patch.media = Some(ldm_ipc::types::MediaSettings { update_tools: switch(value)?, ..media });
            }
            Self::Proxy => patch.proxy = Some(self::proxy(value, proxy)?),
            Self::NoProxy => patch.proxy = Some(ProxySettings { bypass: bypass(value), ..proxy }),
            Self::Mirrors => patch.use_mirrors = Some(switch(value)?),
            Self::GithubProxies => patch.github_proxies = Some(addresses(value)?),
            Self::UploadLimit => patch.upload_limit = Some(speed(value)?),
            Self::SeedRatio => patch.seed_ratio = Some(ratio(value)?),
            Self::TorrentPort => patch.torrent_port = Some(port(value)?),
            Self::TorrentUpnp => patch.torrent_upnp = Some(switch(value)?),
            Self::ExtraTrackers => patch.extra_trackers = Some(switch(value)?),
            Self::TrackerLists => patch.tracker_lists = Some(addresses(value)?),
        }
        Ok(patch)
    }
}

/// The engine clamps numbers to what it supports.
pub fn is_applied(patch: &SettingsPatch, settings: &Settings) -> bool {
    let settings = json!(settings);
    let patch = json!(patch);
    let mut numbers = patch.as_object().into_iter().flatten().filter(|(_, value)| value.is_number());
    numbers.all(|(name, value)| settings[name] == *value)
}

/// For scripts, without the password of a proxy.
pub fn to_json(settings: &Settings) -> Value {
    let mut value = json!(settings);
    value["proxy"]["url"] = json!(secret::mask(&settings.proxy.url));
    value
}

pub fn category<'a>(settings: &'a Settings, name: &str) -> Result<&'a Category, String> {
    let is_it = |category: &&Category| {
        category.id.eq_ignore_ascii_case(name) || category.name.to_lowercase() == name.to_lowercase()
    };
    settings.categories.iter().find(is_it).ok_or_else(|| {
        let known: Vec<String> = settings.categories.iter().map(|category| clean(&category.id)).collect();
        format!("there is no category '{}'. Categories: {}", clean(name), known.join(", "))
    })
}

fn is_nothing(value: &str) -> bool {
    matches!(value, "" | "none" | "off")
}

fn list(value: &str) -> Vec<String> {
    if is_nothing(value) {
        return Vec::new();
    }
    value.split([',', ' ']).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

pub fn bypass(value: &str) -> Vec<String> {
    let entry = |word: String| if word == LOCAL { ProxySettings::LOCAL.to_owned() } else { word };
    list(value).into_iter().map(entry).collect()
}

fn proxy(value: &str, before: ProxySettings) -> Result<ProxySettings, String> {
    Ok(match value.to_ascii_lowercase().as_str() {
        "system" => ProxySettings { mode: ProxyMode::System, ..before },
        "none" | "off" | "" => ProxySettings { mode: ProxyMode::None, ..before },
        _ if value.contains(char::is_whitespace) => {
            return Err("A proxy is system, none or an address such as socks5h://127.0.0.1:1080".into());
        }
        _ => ProxySettings { mode: ProxyMode::Manual, url: secret::unmask(value, &before.url)?, ..before },
    })
}

pub fn number(word: &str) -> Result<u32, String> {
    word.parse().map_err(|_| format!("'{word}' is not a whole number"))
}

pub fn speed(word: &str) -> Result<u64, String> {
    format::parse_speed(word)
        .ok_or_else(|| format!("'{word}' is not a speed. Examples: 500k, 1.5M, unlimited"))
}

pub fn switch(word: &str) -> Result<bool, String> {
    match word.to_ascii_lowercase().as_str() {
        "on" | "yes" | "true" | "1" => Ok(true),
        "off" | "no" | "false" | "0" => Ok(false),
        _ => Err(format!("'{word}' is neither on nor off")),
    }
}

/// `None` for the best.
pub fn quality(word: &str) -> Result<Option<u32>, String> {
    let lower = word.to_ascii_lowercase();
    match lower.as_str() {
        "best" => return Ok(None),
        "4k" => return Ok(Some(2160)),
        "8k" => return Ok(Some(4320)),
        _ => {}
    }
    let lines = lower.trim_end_matches('p').parse().ok().filter(|lines| (100..=10_000).contains(lines));
    lines.map(Some).ok_or_else(|| format!("'{word}' is not a quality. Examples: best, 1080, 720"))
}

/// As sites call them, such as "en" or "pt-BR".
pub fn languages(value: &str) -> Result<Vec<String>, String> {
    let languages = list(value);
    let is_language = |word: &String| {
        word.len() <= 40 && word.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    match languages.iter().find(|word| !is_language(word)) {
        Some(wrong) => Err(format!("'{wrong}' is not a language. Examples: en,bn or none")),
        None => Ok(languages),
    }
}

fn addresses(value: &str) -> Result<Vec<String>, String> {
    let addresses = list(value);
    match addresses.iter().find(|word| !word.contains("://")) {
        Some(wrong) => Err(format!("'{wrong}' is not an address. Example: https://gh-proxy.com, or none")),
        None => Ok(addresses),
    }
}

fn ratio(word: &str) -> Result<u32, String> {
    let digits = word.trim_end_matches('%').trim_end();
    digits.parse().map_err(|_| {
        format!("'{word}' is not a ratio. 100 means until as much was sent as received, 0 not at all")
    })
}

fn port(word: &str) -> Result<u16, String> {
    if word == "any" {
        return Ok(0);
    }
    word.parse().map_err(|_| format!("'{word}' is not a port. Use a number up to 65535, or any"))
}

/// A program and its arguments. Quotes work as in a shell; a backslash is one, because of Windows.
fn words(text: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in text.chars() {
        match (c, quote) {
            (c, Some(open)) if c == open => quote = None,
            ('"' | '\'', None) => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (c, None) if c.is_whitespace() => words.extend(word.take()),
            (c, _) => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("A quote is not closed".into());
    }
    words.extend(word);
    Ok(words)
}

fn quote(word: &str) -> String {
    let is_plain = |c: char| !c.is_whitespace() && c != '"' && c != '\'';
    if !word.is_empty() && word.chars().all(is_plain) {
        return word.to_owned();
    }
    let parts: Vec<String> = word.split('"').map(|part| format!("\"{part}\"")).collect();
    parts.join("'\"'")
}

#[cfg(test)]
mod tests {
    use ldm_ipc::types::{MediaSettings, TimeWindow};

    use super::*;

    fn changed(settings: &Settings, patch: &SettingsPatch) -> Settings {
        let mut value = json!(settings);
        for (name, new) in json!(patch).as_object().unwrap() {
            value[name] = new.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn what_is_shown_can_be_entered_again() {
        let window = TimeWindow { is_on: true, days: 0b1_1111, from: 540, to: 1020 };
        let unusual = Settings {
            download_dir: "/data/my files".into(),
            speed_limit: 1_500_000,
            github_proxies: vec!["https://a.example".into(), "https://b.example".into()],
            tracker_lists: Vec::new(),
            torrent_port: 51413,
            download_hours: window,
            slow_hours: window,
            slow_now: true,
            unpack: true,
            run_after: vec!["/opt/my scan".into(), "--say=\"it's\"".into(), String::new(), "{file}".into()],
            proxy: ProxySettings {
                mode: ProxyMode::Manual,
                url: "socks5h://ada:secret@proxy.example:1080".into(),
                bypass: vec!["<local>".into(), "example.org".into(), "10.0.0.0/8".into()],
            },
            media: MediaSettings {
                format: MediaFormat::Mp3,
                max_height: Some(720),
                subtitles: vec!["en".into(), "pt-BR".into()],
                update_tools: false,
            },
            ..Settings::default()
        };
        let usual = Settings { download_dir: "/home/ada".into(), ..Settings::default() };
        for settings in [unusual, usual] {
            let mut again = settings.clone();
            for key in Key::all() {
                let text = key.text(&settings);
                let patch = key.patch(&text, &again).unwrap_or_else(|error| panic!("{key:?}: {error}"));
                again = changed(&again, &patch);
                assert!(!text.contains("secret"));
            }
            assert_eq!(again, settings);
        }
    }

    #[test]
    fn values_in_words() {
        let current = Settings::default();
        let patch = |key: Key, value: &str| key.patch(value, &current);
        assert_eq!(patch(Key::SpeedLimit, "2M").unwrap().speed_limit, Some(2_000_000));
        assert_eq!(patch(Key::Mirrors, "Off").unwrap().use_mirrors, Some(false));
        assert_eq!(patch(Key::SeedRatio, "150%").unwrap().seed_ratio, Some(150));
        assert_eq!(patch(Key::TorrentPort, "any").unwrap().torrent_port, Some(0));
        assert_eq!(patch(Key::VideoQuality, "1080p").unwrap().media.unwrap().max_height, Some(1080));
        assert_eq!(patch(Key::VideoQuality, "4K").unwrap().media.unwrap().max_height, Some(2160));
        assert_eq!(
            patch(Key::RunAfter, "scan 'my file' \"\" a'b'c").unwrap().run_after.unwrap(),
            ["scan", "my file", "", "abc"]
        );
        assert_eq!(patch(Key::Connections, "default").unwrap().connections, Some(8));
        assert_eq!(patch(Key::SlowHours, "on").unwrap().slow_hours.map(|hours| hours.is_on), Some(true));
        let proxy = patch(Key::Proxy, "socks5h://127.0.0.1:1080").unwrap().proxy.unwrap();
        assert_eq!(proxy.bypass, ["<local>"]);
        let direct = patch(Key::NoProxy, "local, corp.example").unwrap().proxy.unwrap().bypass;
        assert_eq!(direct, ["<local>", "corp.example"]);
        assert_eq!((proxy.mode, proxy.url.as_str()), (ProxyMode::Manual, "socks5h://127.0.0.1:1080"));
        for (key, wrong) in [
            (Key::Connections, "many"),
            (Key::Mirrors, "maybe"),
            (Key::TorrentPort, "70000"),
            (Key::GithubProxies, "a.com"),
            (Key::SlowLimit, "unlimited"),
            (Key::VideoQuality, "good"),
            (Key::VideoFormat, "avi"),
            (Key::VideoSubtitles, "en;rm"),
            (Key::RunAfter, "scan 'file"),
            (Key::DownloadHours, "at night"),
            (Key::Proxy, "a b"),
            (Key::DownloadDir, " "),
        ] {
            assert!(patch(key, wrong).is_err(), "{key:?} {wrong}");
        }
    }

    #[test]
    fn names_are_unique_and_known() {
        let names: Vec<&str> = Key::all().map(Key::name).collect();
        let mut unique = names.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), names.len());
        assert!(Key::all().all(|key| Key::parse(key.name()) == Ok(key)));
        assert_eq!(Key::parse("speed_limit"), Ok(Key::SpeedLimit));
        assert_eq!(Key::parse("upnp"), Ok(Key::TorrentUpnp));
        assert!(Key::parse("colour").unwrap_err().contains("unknown setting"));
    }

    #[test]
    fn numbers_out_of_range_are_noticed() {
        let patch = SettingsPatch { connections: Some(99), ..SettingsPatch::default() };
        assert!(!is_applied(&patch, &Settings { connections: 32, ..Settings::default() }));
        assert!(is_applied(&patch, &Settings { connections: 99, ..Settings::default() }));
    }

    #[test]
    fn categories_by_id_or_name() {
        let settings = Settings::default();
        assert_eq!(category(&settings, "video").unwrap().name, "Videos");
        assert_eq!(category(&settings, "DOCUMENTS").unwrap().id, "document");
        assert!(category(&settings, "x").unwrap_err().contains("video, music"));
    }
}
