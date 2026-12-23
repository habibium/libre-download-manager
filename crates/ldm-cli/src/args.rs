//! Command line parsing. Reads no files and does not talk to the engine.

use std::ffi::OsString;
use std::path::PathBuf;

use ldm_ipc::types::{DownloadId, Priority, SettingsPatch, format};
use lexopt::prelude::*;
use lexopt::{Error, Parser};

use crate::torrent::{self, Selection, is_magnet};

pub const HELP: &str = "\
Download manager for the terminal.

Usage: ldm                      Open the full screen, if this is a terminal
       ldm <command> [options]

Commands:
  add <link>...             Start downloading. 'ldm add --help' lists the options
  list                      Show all downloads
      --json                Print them as JSON
  tui [<link>...]           Open the full screen, with a form for these links
  follow [<id>...]          Show live progress until the downloads finish;
                            without an ID, of everything that is running
  info <id>                 Show speed, parts, sources and dates of a download
      --json                Print them as JSON
  pause <id>...|all         Pause
  resume <id>...|all        Continue paused downloads. With an ID also retries failed
                            and restarts cancelled ones
  cancel <id>...|all        Stop and delete the partial data
  remove <id>...            Drop from the list, including partial data
      --delete-file         Also delete the finished file
  priority <id>... high|normal|low
                            High ones start first and get more of a limited speed
  limit <id> <speed>        Limit one download: 500k, 1.5M or 'unlimited'
  files <id>|<torrent>      List the files of a torrent. Before it is added, give its
                            magnet link or .torrent file
      --select <numbers>    Choose what to download, such as 1,3-5 or all
      --json                Print them as JSON
  clear                     Drop completed, failed and cancelled downloads from the list
  stats                     Show how much was downloaded, day by day
      --days <n>            For so many days, 7 by default and 31 at most
      --json                Print the numbers as JSON
  settings [<key> [<value>]]
                            Show or change a setting. Without a key, list them all
      --json                Print them as JSON
  stop                      Stop the background engine. Unfinished downloads continue
                            the next time it runs

Options:
  -h, --help                Show this help
  -V, --version             Show the version

Downloads run in a background engine that starts when needed, so they continue after
this command ends.

Exit status: 0 success, 1 something failed, 2 wrong usage.
";

pub const ADD_HELP: &str = "\
Start downloading one or more files.

Usage: ldm add <link>... [options]

A link starts with http, https or magnet. The name of a local .torrent file works too.

Options:
  -d, --dir <directory>     Where to save. Default: the 'download-dir' setting
  -o, --output <name>       File name, for a single link. May include a directory
  -i, --from-file <file>    Add the links in this file, one per line. '-' reads
                            standard input
  -p, --priority <level>    high, normal or low
  -c, --connections <n>     Connections for this download
      --limit <speed>       Speed limit, such as 500k or 1.5M
      --checksum <sum>      Check the finished file, such as sha256:9f86d0...
      --mirror <link>       Another address of the same file. Can be repeated
      --files <numbers>     What to download from a torrent, such as 1,3-5.
                            'ldm files <torrent>' shows the numbers
      --paused              Add without starting
  -f, --follow              Show progress until the downloads finish
      --json                Print what was added as JSON
  -H, --header <header>     Extra request header 'Name: value'. Can be repeated
      --cookie <cookies>    Cookies as 'name=value; name2=value2'
      --referer <url>       Address of the page that links to the file
      --user-agent <text>   Browser identification to send
  -h, --help                Show this help

Other users of this computer can see the command line. To keep a header or cookie secret,
read it from a file with '--cookie @FILE' or '--header @FILE' (one header per line).
'@-' reads standard input.
";

#[derive(Debug, PartialEq)]
pub enum Command {
    /// Nothing was asked for.
    Start,
    Help(&'static str),
    Version,
    Add(Box<Add>),
    List {
        json: bool,
    },
    Tui(Vec<String>),
    Info {
        id: DownloadId,
        json: bool,
    },
    Files {
        target: Torrent,
        select: Option<Selection>,
        json: bool,
    },
    Priority(Vec<DownloadId>, Priority),
    Stats {
        days: usize,
        json: bool,
    },
    Follow(Vec<DownloadId>),
    Pause(Targets),
    Resume(Targets),
    Cancel(Targets),
    Remove {
        ids: Vec<DownloadId>,
        delete_file: bool,
    },
    Limit {
        id: DownloadId,
        speed: u64,
    },
    Clear,
    ShowSettings {
        key: Option<Key>,
        json: bool,
    },
    ChangeSetting(Key, String),
    Stop,
    /// For the completion of the shells.
    CompleteIds,
}

#[derive(Debug, PartialEq)]
pub enum Torrent {
    Added(DownloadId),
    /// A link or the name of a file.
    New(String),
}

#[derive(Debug, PartialEq)]
pub enum Targets {
    All,
    Ids(Vec<DownloadId>),
}

#[derive(Debug, Default, PartialEq)]
pub struct Add {
    pub urls: Vec<String>,
    /// Holds more of them, one per line.
    pub list: Option<Text>,
    pub directory: Option<PathBuf>,
    pub output: Option<PathBuf>,
    pub headers: Vec<Text>,
    pub cookie: Option<Text>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub connections: Option<u32>,
    pub limit: u64,
    pub priority: Priority,
    pub checksum: Option<String>,
    pub mirrors: Vec<String>,
    pub files: Option<Selection>,
    pub paused: bool,
    pub follow: bool,
    pub json: bool,
}

/// An option value that may be kept off the command line.
#[derive(Debug, PartialEq)]
pub enum Text {
    Inline(String),
    File(PathBuf),
    Stdin,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Key {
    DownloadDir,
    Connections,
    MaxConcurrent,
    SpeedLimit,
    MaxRetries,
    Mirrors,
    GithubProxies,
    UploadLimit,
    SeedRatio,
    TorrentPort,
    TorrentUpnp,
}

impl Key {
    pub const ALL: [Self; 11] = [
        Self::DownloadDir,
        Self::Connections,
        Self::MaxConcurrent,
        Self::SpeedLimit,
        Self::MaxRetries,
        Self::Mirrors,
        Self::GithubProxies,
        Self::UploadLimit,
        Self::SeedRatio,
        Self::TorrentPort,
        Self::TorrentUpnp,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::DownloadDir => "download-dir",
            Self::Connections => "connections",
            Self::MaxConcurrent => "max-concurrent",
            Self::SpeedLimit => "speed-limit",
            Self::MaxRetries => "max-retries",
            Self::Mirrors => "mirrors",
            Self::GithubProxies => "github-proxies",
            Self::UploadLimit => "upload-limit",
            Self::SeedRatio => "seed-ratio",
            Self::TorrentPort => "torrent-port",
            Self::TorrentUpnp => "torrent-upnp",
        }
    }

    fn parse(name: &str) -> Result<Self, Error> {
        let name = match name.replace('_', "-").as_str() {
            "use-mirrors" => "mirrors".to_owned(),
            "upnp" => "torrent-upnp".to_owned(),
            name => name.to_owned(),
        };
        Self::ALL.into_iter().find(|key| key.name() == name).ok_or_else(|| {
            let known = Self::ALL.map(Self::name).join(", ");
            format!("unknown setting '{name}'. Settings: {known}").into()
        })
    }

    /// `DownloadDir` is taken as is; the caller resolves relative paths.
    pub fn patch(self, value: &str) -> Result<SettingsPatch, Error> {
        let mut patch = SettingsPatch::default();
        match self {
            Self::DownloadDir => patch.download_dir = Some(value.into()),
            Self::Connections => patch.connections = Some(number(value)?),
            Self::MaxConcurrent => patch.max_concurrent = Some(number(value)?),
            Self::SpeedLimit => patch.speed_limit = Some(speed(value)?),
            Self::MaxRetries => patch.max_retries = Some(number(value)?),
            Self::Mirrors => patch.use_mirrors = Some(switch(value)?),
            Self::GithubProxies => patch.github_proxies = Some(addresses(value)?),
            Self::UploadLimit => patch.upload_limit = Some(speed(value)?),
            Self::SeedRatio => patch.seed_ratio = Some(ratio(value)?),
            Self::TorrentPort => patch.torrent_port = Some(port(value)?),
            Self::TorrentUpnp => patch.torrent_upnp = Some(switch(value)?),
        }
        Ok(patch)
    }
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut parser = Parser::from_args(args);
    let name = match parser.next()? {
        None => return Ok(Command::Start),
        Some(Short('h') | Long("help")) => return Ok(Command::Help(HELP)),
        Some(Short('V') | Long("version")) => return Ok(Command::Version),
        Some(Value(name)) => name.string()?,
        Some(other) => return Err(other.unexpected()),
    };
    match name.as_str() {
        "help" => Ok(Command::Help(HELP)),
        "add" => parse_add(parser),
        "list" | "ls" => parse_rest(parser, Some("json"), |words, json| {
            none(words)?;
            Ok(Command::List { json })
        }),
        "tui" => simple(parser, |words| Ok(Command::Tui(words.to_vec()))),
        "info" | "show" => parse_rest(parser, Some("json"), |words, json| match words {
            [word] => Ok(Command::Info { id: id(word)?, json }),
            _ => Err("usage: ldm info <id>".into()),
        }),
        "files" => parse_files(parser),
        "priority" => simple(parser, |words| match words {
            [ids @ .., level] if !ids.is_empty() => Ok(Command::Priority(self::ids(ids)?, priority(level)?)),
            _ => Err("usage: ldm priority <id>... high|normal|low".into()),
        }),
        "stats" => parse_stats(parser),
        "complete" => simple(parser, |words| match words {
            [what] if what == "ids" => Ok(Command::CompleteIds),
            _ => Err("usage: ldm complete ids".into()),
        }),
        "follow" => simple(parser, |words| Ok(Command::Follow(ids(words)?))),
        "pause" => simple(parser, |words| Ok(Command::Pause(targets(words)?))),
        "resume" => simple(parser, |words| Ok(Command::Resume(targets(words)?))),
        "cancel" => simple(parser, |words| Ok(Command::Cancel(targets(words)?))),
        "remove" | "rm" => parse_rest(parser, Some("delete-file"), |words, delete_file| {
            if words == ["all"] {
                return Err(
                    "'remove' needs IDs. 'ldm cancel all' followed by 'ldm clear' empties the list".into()
                );
            }
            Ok(Command::Remove { ids: at_least_one(words)?, delete_file })
        }),
        "limit" => simple(parser, |words| match words {
            [target, limit] => Ok(Command::Limit { id: id(target)?, speed: speed(limit)? }),
            _ => Err("usage: ldm limit <id> <speed>".into()),
        }),
        "settings" => parse_rest(parser, Some("json"), |words, json| match words {
            [] => Ok(Command::ShowSettings { key: None, json }),
            _ if json => Err("--json shows all settings, so it takes no key".into()),
            [key] => Ok(Command::ShowSettings { key: Some(Key::parse(key)?), json }),
            [key, value] => Ok(Command::ChangeSetting(Key::parse(key)?, value.clone())),
            _ => Err("usage: ldm settings [<key> [<value>]]".into()),
        }),
        "clear" => simple(parser, |words| none(words).map(|()| Command::Clear)),
        "stop" => simple(parser, |words| none(words).map(|()| Command::Stop)),
        url if url.contains("://") || is_magnet(url) => {
            Err("to download a link, use 'ldm add <link>'".into())
        }
        other => Err(format!("unknown command '{other}'. 'ldm --help' lists them").into()),
    }
}

fn parse_add(mut parser: Parser) -> Result<Command, Error> {
    let mut add = Add::default();
    while let Some(arg) = parser.next()? {
        match arg {
            Value(url) => add.urls.push(url.string()?),
            Short('d') | Long("dir") => add.directory = Some(parser.value()?.into()),
            Short('o') | Long("output") => add.output = Some(parser.value()?.into()),
            Short('H') | Long("header") => add.headers.push(text(parser.value()?)?),
            Long("cookie") => add.cookie = Some(text(parser.value()?)?),
            Long("referer" | "referrer") => add.referer = Some(parser.value()?.string()?),
            Long("user-agent") => add.user_agent = Some(parser.value()?.string()?),
            Short('c') | Long("connections") => add.connections = Some(number(&parser.value()?.string()?)?),
            Long("limit") => add.limit = speed(&parser.value()?.string()?)?,
            Short('i') | Long("from-file") => {
                let name = parser.value()?;
                add.list = Some(if name == "-" { Text::Stdin } else { Text::File(name.into()) });
            }
            Short('p') | Long("priority") => add.priority = priority(&parser.value()?.string()?)?,
            Long("checksum") => add.checksum = Some(torrent::checksum(&parser.value()?.string()?)?),
            Long("mirror") => add.mirrors.push(parser.value()?.string()?),
            Long("files") => add.files = Some(Selection::parse(&parser.value()?.string()?)?),
            Long("paused") => add.paused = true,
            Short('f') | Long("follow") => add.follow = true,
            Long("json") => add.json = true,
            Short('h') | Long("help") => return Ok(Command::Help(ADD_HELP)),
            _ => return Err(arg.unexpected()),
        }
    }
    if add.urls.is_empty() && add.list.is_none() {
        return Err("no link given. 'ldm add --help' shows the options".into());
    }
    if add.urls.len() + usize::from(add.list.is_some()) > 1 {
        let single = [
            (add.output.is_some(), "--output works with a single link; use --dir for several"),
            (add.checksum.is_some(), "--checksum works with a single link"),
            (!add.mirrors.is_empty(), "--mirror works with a single link"),
            (add.files.is_some(), "--files works with a single torrent"),
        ];
        if let Some((_, message)) = single.into_iter().find(|(given, _)| *given) {
            return Err(message.into());
        }
    }
    if add.paused && add.follow {
        return Err("--paused and --follow cannot be combined".into());
    }
    if add.json && add.follow {
        return Err("--json and --follow cannot be combined".into());
    }
    let from_stdin =
        add.headers.iter().chain(&add.cookie).chain(&add.list).filter(|text| **text == Text::Stdin).count();
    if from_stdin > 1 {
        return Err("only one option can read standard input".into());
    }
    Ok(Command::Add(Box::new(add)))
}

fn parse_files(mut parser: Parser) -> Result<Command, Error> {
    let (mut words, mut select, mut json) = (Vec::new(), None, false);
    while let Some(arg) = parser.next()? {
        match arg {
            Value(word) => words.push(word.string()?),
            Long("select") => select = Some(Selection::parse(&parser.value()?.string()?)?),
            Long("json") => json = true,
            Short('h') | Long("help") => return Ok(Command::Help(HELP)),
            _ => return Err(arg.unexpected()),
        }
    }
    let target = match words.as_slice() {
        [word] => word.parse().map_or_else(|_| Torrent::New(word.clone()), Torrent::Added),
        _ => return Err("usage: ldm files <id> [--select <numbers>]".into()),
    };
    if select.is_some() && matches!(target, Torrent::New(_)) {
        return Err("--select needs the ID of a download. For a new torrent, use 'ldm add --files'".into());
    }
    Ok(Command::Files { target, select, json })
}

fn parse_stats(mut parser: Parser) -> Result<Command, Error> {
    let (mut days, mut json) = (7, false);
    while let Some(arg) = parser.next()? {
        match arg {
            Long("days") => days = number(&parser.value()?.string()?)?,
            Long("json") => json = true,
            Short('h') | Long("help") => return Ok(Command::Help(HELP)),
            _ => return Err(arg.unexpected()),
        }
    }
    if !(1..=31).contains(&days) {
        return Err("--days takes a number from 1 to 31".into());
    }
    Ok(Command::Stats { days: days as usize, json })
}

fn simple(parser: Parser, build: impl FnOnce(&[String]) -> Result<Command, Error>) -> Result<Command, Error> {
    parse_rest(parser, None, |words, _| build(words))
}

/// Collects positional arguments and one optional `--flag`.
fn parse_rest(
    mut parser: Parser,
    flag: Option<&str>,
    build: impl FnOnce(&[String], bool) -> Result<Command, Error>,
) -> Result<Command, Error> {
    let mut words = Vec::new();
    let mut flag_set = false;
    while let Some(arg) = parser.next()? {
        match arg {
            Value(word) => words.push(word.string()?),
            Short('h') | Long("help") => return Ok(Command::Help(HELP)),
            Long(name) if Some(name) == flag => flag_set = true,
            _ => return Err(arg.unexpected()),
        }
    }
    build(&words, flag_set)
}

fn none(words: &[String]) -> Result<(), Error> {
    match words.first() {
        None => Ok(()),
        Some(word) => Err(format!("unexpected argument '{word}'").into()),
    }
}

fn targets(words: &[String]) -> Result<Targets, Error> {
    if words == ["all"] { Ok(Targets::All) } else { at_least_one(words).map(Targets::Ids) }
}

fn at_least_one(words: &[String]) -> Result<Vec<DownloadId>, Error> {
    if words.is_empty() {
        return Err("no download ID given. 'ldm list' shows the IDs".into());
    }
    ids(words)
}

fn ids(words: &[String]) -> Result<Vec<DownloadId>, Error> {
    let mut ids = Vec::with_capacity(words.len());
    for word in words {
        let id = id(word)?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

fn id(word: &str) -> Result<DownloadId, Error> {
    word.parse().map_err(|_| format!("'{word}' is not a download ID. 'ldm list' shows the IDs").into())
}

fn number(word: &str) -> Result<u32, Error> {
    word.parse().map_err(|_| format!("'{word}' is not a whole number").into())
}

fn speed(word: &str) -> Result<u64, Error> {
    format::parse_speed(word)
        .ok_or_else(|| format!("'{word}' is not a speed. Examples: 500k, 1.5M, unlimited").into())
}

fn priority(word: &str) -> Result<Priority, Error> {
    match word.to_ascii_lowercase().as_str() {
        "high" => Ok(Priority::High),
        "normal" => Ok(Priority::Normal),
        "low" => Ok(Priority::Low),
        _ => Err(format!("'{word}' is not a priority. Use high, normal or low").into()),
    }
}

fn switch(word: &str) -> Result<bool, Error> {
    match word.to_ascii_lowercase().as_str() {
        "on" | "yes" | "true" | "1" => Ok(true),
        "off" | "no" | "false" | "0" => Ok(false),
        _ => Err(format!("'{word}' is neither on nor off").into()),
    }
}

fn addresses(value: &str) -> Result<Vec<String>, Error> {
    if matches!(value.trim(), "" | "none" | "off") {
        return Ok(Vec::new());
    }
    let words = value.split([',', ' ']).filter(|word| !word.is_empty());
    words
        .map(|word| match word.contains("://") {
            true => Ok(word.to_owned()),
            false => {
                Err(format!("'{word}' is not an address. Example: https://gh-proxy.com, or none").into())
            }
        })
        .collect()
}

fn ratio(word: &str) -> Result<u32, Error> {
    let digits = word.trim().trim_end_matches('%').trim_end();
    digits.parse().map_err(|_| {
        format!("'{word}' is not a ratio. 100 means until as much was sent as received, 0 not at all").into()
    })
}

fn port(word: &str) -> Result<u16, Error> {
    if word == "any" {
        return Ok(0);
    }
    word.parse().map_err(|_| format!("'{word}' is not a port. Use a number up to 65535, or any").into())
}

fn text(value: OsString) -> Result<Text, Error> {
    let value = value.string()?;
    Ok(match value.strip_prefix('@') {
        Some("-") => Text::Stdin,
        Some(path) => Text::File(path.into()),
        None => Text::Inline(value),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Command, String> {
        parse(line.split_whitespace().map(OsString::from)).map_err(|error| error.to_string())
    }

    fn add(line: &str) -> Add {
        match parsed(line) {
            Ok(Command::Add(add)) => *add,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn add_with_every_option() {
        let parsed = add("add https://e.com/a -d iso -o b.iso -HAccept:*/* --header=@secret --cookie @- \
             --referer https://e.com --user-agent UA -c 4 --limit 1.5M -f \
             -p HIGH --checksum md5:00112233445566778899aabbccddeeff --mirror https://m.com/a \
             --mirror https://n.com/a --files 2-3");
        assert_eq!(
            parsed,
            Add {
                urls: vec!["https://e.com/a".into()],
                list: None,
                directory: Some("iso".into()),
                output: Some("b.iso".into()),
                headers: vec![Text::Inline("Accept:*/*".into()), Text::File("secret".into())],
                cookie: Some(Text::Stdin),
                referer: Some("https://e.com".into()),
                user_agent: Some("UA".into()),
                connections: Some(4),
                limit: 1_500_000,
                priority: Priority::High,
                checksum: Some("md5:00112233445566778899aabbccddeeff".into()),
                mirrors: vec!["https://m.com/a".into(), "https://n.com/a".into()],
                files: Some(Selection::parse("2-3").unwrap()),
                paused: false,
                follow: true,
                json: false,
            }
        );
    }

    #[test]
    fn add_rejects_contradictions() {
        assert!(parsed("add").unwrap_err().contains("no link"));
        assert!(parsed("add a b -o c").unwrap_err().contains("--output"));
        assert!(parsed("add a --paused -f").unwrap_err().contains("--paused"));
        assert!(parsed("add a --cookie @- -H @-").unwrap_err().contains("standard input"));
        assert!(parsed("add a --limit fast").unwrap_err().contains("not a speed"));
        assert!(parsed("add a --bogus").is_err());
        assert!(parsed("add a b --mirror c").unwrap_err().contains("--mirror"));
        assert!(parsed("add a -i list --files 1").unwrap_err().contains("--files"));
        assert!(parsed("add -i - --cookie @-").unwrap_err().contains("standard input"));
        assert!(parsed("add a --checksum abc").unwrap_err().contains("not a checksum"));
        assert!(parsed("add a --priority urgent").unwrap_err().contains("high, normal or low"));
    }

    #[test]
    fn links_come_from_a_file_or_standard_input() {
        assert_eq!(add("add --from-file links.txt").list, Some(Text::File("links.txt".into())));
        assert_eq!(add("add a -i -").list, Some(Text::Stdin));
    }

    #[test]
    fn urls_after_a_double_dash_are_not_options() {
        assert_eq!(add("add -- -x").urls, ["-x"]);
    }

    #[test]
    fn targets_are_ids_or_all() {
        assert_eq!(parsed("pause all"), Ok(Command::Pause(Targets::All)));
        assert_eq!(parsed("resume 3 1 3"), Ok(Command::Resume(Targets::Ids(vec![3, 1]))));
        assert!(parsed("cancel").unwrap_err().contains("no download ID"));
        assert!(parsed("cancel all 3").unwrap_err().contains("'all' is not"));
        assert!(parsed("pause -1").is_err());
    }

    #[test]
    fn remove_needs_explicit_ids() {
        assert_eq!(parsed("remove 7 --delete-file"), Ok(Command::Remove { ids: vec![7], delete_file: true }));
        assert!(parsed("remove all --delete-file").unwrap_err().contains("needs IDs"));
    }

    #[test]
    fn settings() {
        let show = |key, json| Ok(Command::ShowSettings { key, json });
        assert_eq!(parsed("settings"), show(None, false));
        assert_eq!(parsed("settings --json"), show(None, true));
        assert_eq!(parsed("settings speed_limit"), show(Some(Key::SpeedLimit), false));
        assert_eq!(parsed("settings upnp"), show(Some(Key::TorrentUpnp), false));
        assert_eq!(
            parsed("settings connections 16"),
            Ok(Command::ChangeSetting(Key::Connections, "16".into()))
        );
        assert!(parsed("settings colour").unwrap_err().contains("download-dir"));
        assert_eq!(Key::SpeedLimit.patch("2M").unwrap().speed_limit, Some(2_000_000));
        assert!(Key::Connections.patch("many").is_err());
        assert_eq!(Key::Mirrors.patch("Off").unwrap().use_mirrors, Some(false));
        assert!(Key::Mirrors.patch("maybe").is_err());
        assert_eq!(Key::SeedRatio.patch("150%").unwrap().seed_ratio, Some(150));
        assert_eq!(Key::TorrentPort.patch("any").unwrap().torrent_port, Some(0));
        assert!(Key::TorrentPort.patch("70000").is_err());
        let proxies = |value| Key::GithubProxies.patch(value).map(|patch| patch.github_proxies.unwrap());
        assert_eq!(proxies("https://a.com,https://b.com").unwrap(), ["https://a.com", "https://b.com"]);
        assert!(proxies("none").unwrap().is_empty());
        assert!(proxies("a.com").is_err());
    }

    #[test]
    fn details_priorities_and_statistics() {
        assert_eq!(parsed("info 3 --json"), Ok(Command::Info { id: 3, json: true }));
        assert!(parsed("info").unwrap_err().contains("ldm info <id>"));
        assert_eq!(parsed("priority 3 4 low"), Ok(Command::Priority(vec![3, 4], Priority::Low)));
        assert!(parsed("priority high").unwrap_err().contains("usage"));
        assert!(parsed("priority 3 4").unwrap_err().contains("not a priority"));
        assert_eq!(parsed("stats --days 31"), Ok(Command::Stats { days: 31, json: false }));
        assert!(parsed("stats --days 0").is_err());
    }

    #[test]
    fn files_of_known_and_new_torrents() {
        let files = |target, select, json| Ok(Command::Files { target, select, json });
        assert_eq!(parsed("files 3"), files(Torrent::Added(3), None, false));
        assert_eq!(
            parsed("files 3 --select 1,3-5 --json"),
            files(Torrent::Added(3), Some(Selection::parse("1,3-5").unwrap()), true)
        );
        assert_eq!(parsed("files a.torrent"), files(Torrent::New("a.torrent".into()), None, false));
        assert!(parsed("files a.torrent --select 1").unwrap_err().contains("ldm add --files"));
    }

    #[test]
    fn help_version_and_mistakes() {
        assert_eq!(parsed(""), Ok(Command::Start));
        assert_eq!(parsed("help"), Ok(Command::Help(HELP)));
        assert_eq!(parsed("tui https://e.com/a"), Ok(Command::Tui(vec!["https://e.com/a".into()])));
        assert_eq!(parsed("pause --help"), Ok(Command::Help(HELP)));
        assert_eq!(parsed("add -h"), Ok(Command::Help(ADD_HELP)));
        assert_eq!(parsed("-V"), Ok(Command::Version));
        assert_eq!(parsed("list --json"), Ok(Command::List { json: true }));
        assert_eq!(parsed("limit 2 500k"), Ok(Command::Limit { id: 2, speed: 500_000 }));
        assert!(parsed("https://e.com/a").unwrap_err().contains("ldm add"));
        assert!(parsed("stop now").unwrap_err().contains("'now'"));
        assert!(parsed("list --delete-file").is_err());
    }

    #[test]
    fn the_shells_complete_everything_in_the_help() {
        let shells = [
            ("bash", include_str!("../completions/ldm.bash"), "--"),
            ("zsh", include_str!("../completions/_ldm"), "--"),
            ("fish", include_str!("../completions/ldm.fish"), "-l "),
        ];
        let is_name = |c: char| c.is_ascii_lowercase() || c == '-';
        let commands = HELP.split("Commands:").nth(1).unwrap().split("Options:").next().unwrap();
        let commands = commands.lines().filter_map(|line| line.strip_prefix("  "));
        let commands = commands.map(|line| line.split(' ').next().unwrap()).filter(|word| !word.is_empty());
        let options = [HELP, ADD_HELP].into_iter().flat_map(|help| help.split("--").skip(1));
        let options: Vec<&str> = options
            .map(|rest| rest.split(|c| !is_name(c)).next().unwrap())
            .filter(|name| !name.is_empty())
            .collect();
        assert!(options.contains(&"from-file") && options.contains(&"select"), "{options:?}");
        let commands: Vec<&str> = commands.collect();
        assert!(commands.contains(&"priority") && commands.len() > 12, "{commands:?}");
        for (shell, script, dashes) in shells {
            let has = |word: &str| {
                script.match_indices(word).any(|(at, _)| {
                    !script[..at].ends_with(is_name) && !script[at + word.len()..].starts_with(is_name)
                })
            };
            for command in commands.iter().copied().chain(Key::ALL.map(Key::name)) {
                assert!(has(command), "{shell} does not know {command}");
            }
            for option in &options {
                let option = format!("{dashes}{option}");
                let found = script.match_indices(&option);
                let mut ends = found.map(|(at, _)| &script[at + option.len()..]);
                assert!(ends.any(|rest| !rest.starts_with(is_name)), "{shell} does not know {option}");
            }
        }
    }
}
