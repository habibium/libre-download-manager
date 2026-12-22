//! Command line parsing. Reads no files and does not talk to the engine.

use std::ffi::OsString;
use std::path::PathBuf;

use ldm_ipc::types::{DownloadId, SettingsPatch, format};
use lexopt::prelude::*;
use lexopt::{Error, Parser};

pub const HELP: &str = "\
Download manager for the terminal.

Usage: ldm <command> [options]

Commands:
  add <url>...              Start downloading. 'ldm add --help' lists the options
  list                      Show all downloads
      --json                Print them as JSON
  follow [<id>...]          Show live progress until the downloads finish;
                            without an ID, of everything that is running
  pause <id>...|all         Pause
  resume <id>...|all        Continue paused downloads. With an ID also retries failed
                            and restarts cancelled ones
  cancel <id>...|all        Stop and delete the partial data
  remove <id>...            Drop from the list, including partial data
      --delete-file         Also delete the finished file
  limit <id> <speed>        Limit one download: 500k, 1.5M or 'unlimited'
  clear                     Drop completed, failed and cancelled downloads from the list
  settings [<key> [<value>]]
                            Show or change download-dir, connections, max-concurrent,
                            speed-limit and max-retries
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

Usage: ldm add <url>... [options]

Options:
  -d, --dir <directory>     Where to save. Default: the 'download-dir' setting
  -o, --output <name>       File name, for a single URL. May include a directory
  -c, --connections <n>     Connections for this download
      --limit <speed>       Speed limit, such as 500k or 1.5M
      --paused              Add without starting
  -f, --follow              Show progress until the downloads finish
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
    Help(&'static str),
    Version,
    Add(Add),
    List { json: bool },
    Follow(Vec<DownloadId>),
    Pause(Targets),
    Resume(Targets),
    Cancel(Targets),
    Remove { ids: Vec<DownloadId>, delete_file: bool },
    Limit { id: DownloadId, speed: u64 },
    Clear,
    ShowSettings(Option<Key>),
    ChangeSetting(Key, String),
    Stop,
}

#[derive(Debug, PartialEq)]
pub enum Targets {
    All,
    Ids(Vec<DownloadId>),
}

#[derive(Debug, Default, PartialEq)]
pub struct Add {
    pub urls: Vec<String>,
    pub directory: Option<PathBuf>,
    pub output: Option<PathBuf>,
    pub headers: Vec<Text>,
    pub cookie: Option<Text>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub connections: Option<u32>,
    pub limit: u64,
    pub paused: bool,
    pub follow: bool,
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
}

impl Key {
    pub const ALL: [Self; 5] =
        [Self::DownloadDir, Self::Connections, Self::MaxConcurrent, Self::SpeedLimit, Self::MaxRetries];

    pub fn name(self) -> &'static str {
        match self {
            Self::DownloadDir => "download-dir",
            Self::Connections => "connections",
            Self::MaxConcurrent => "max-concurrent",
            Self::SpeedLimit => "speed-limit",
            Self::MaxRetries => "max-retries",
        }
    }

    fn parse(name: &str) -> Result<Self, Error> {
        let name = name.replace('_', "-");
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
        }
        Ok(patch)
    }
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut parser = Parser::from_args(args);
    let name = match parser.next()? {
        None | Some(Short('h') | Long("help")) => return Ok(Command::Help(HELP)),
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
        "settings" => simple(parser, |words| match words {
            [] => Ok(Command::ShowSettings(None)),
            [key] => Ok(Command::ShowSettings(Some(Key::parse(key)?))),
            [key, value] => Ok(Command::ChangeSetting(Key::parse(key)?, value.clone())),
            _ => Err("usage: ldm settings [<key> [<value>]]".into()),
        }),
        "clear" => simple(parser, |words| none(words).map(|()| Command::Clear)),
        "stop" => simple(parser, |words| none(words).map(|()| Command::Stop)),
        url if url.contains("://") => Err("to download a link, use 'ldm add <url>'".into()),
        other => Err(format!("unknown command '{other}'").into()),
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
            Long("paused") => add.paused = true,
            Short('f') | Long("follow") => add.follow = true,
            Short('h') | Long("help") => return Ok(Command::Help(ADD_HELP)),
            _ => return Err(arg.unexpected()),
        }
    }
    if add.urls.is_empty() {
        return Err("no URL given. 'ldm add --help' shows the options".into());
    }
    if add.output.is_some() && add.urls.len() > 1 {
        return Err("--output works with a single URL; use --dir for several".into());
    }
    if add.paused && add.follow {
        return Err("--paused and --follow cannot be combined".into());
    }
    let from_stdin = add.headers.iter().chain(&add.cookie).filter(|text| **text == Text::Stdin).count();
    if from_stdin > 1 {
        return Err("only one option can read standard input".into());
    }
    Ok(Command::Add(add))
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
            Ok(Command::Add(add)) => add,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn add_with_every_option() {
        let parsed = add("add https://e.com/a -d iso -o b.iso -HAccept:*/* --header=@secret --cookie @- \
             --referer https://e.com --user-agent UA -c 4 --limit 1.5M -f");
        assert_eq!(
            parsed,
            Add {
                urls: vec!["https://e.com/a".into()],
                directory: Some("iso".into()),
                output: Some("b.iso".into()),
                headers: vec![Text::Inline("Accept:*/*".into()), Text::File("secret".into())],
                cookie: Some(Text::Stdin),
                referer: Some("https://e.com".into()),
                user_agent: Some("UA".into()),
                connections: Some(4),
                limit: 1_500_000,
                paused: false,
                follow: true,
            }
        );
    }

    #[test]
    fn add_rejects_contradictions() {
        assert!(parsed("add").unwrap_err().contains("no URL"));
        assert!(parsed("add a b -o c").unwrap_err().contains("--output"));
        assert!(parsed("add a --paused -f").unwrap_err().contains("--paused"));
        assert!(parsed("add a --cookie @- -H @-").unwrap_err().contains("standard input"));
        assert!(parsed("add a --limit fast").unwrap_err().contains("not a speed"));
        assert!(parsed("add a --bogus").is_err());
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
        assert_eq!(parsed("settings"), Ok(Command::ShowSettings(None)));
        assert_eq!(parsed("settings speed_limit"), Ok(Command::ShowSettings(Some(Key::SpeedLimit))));
        assert_eq!(
            parsed("settings connections 16"),
            Ok(Command::ChangeSetting(Key::Connections, "16".into()))
        );
        assert!(parsed("settings colour").unwrap_err().contains("download-dir"));
        assert_eq!(Key::SpeedLimit.patch("2M").unwrap().speed_limit, Some(2_000_000));
        assert!(Key::Connections.patch("many").is_err());
    }

    #[test]
    fn help_version_and_mistakes() {
        assert_eq!(parsed(""), Ok(Command::Help(HELP)));
        assert_eq!(parsed("pause --help"), Ok(Command::Help(HELP)));
        assert_eq!(parsed("add -h"), Ok(Command::Help(ADD_HELP)));
        assert_eq!(parsed("-V"), Ok(Command::Version));
        assert_eq!(parsed("list --json"), Ok(Command::List { json: true }));
        assert_eq!(parsed("limit 2 500k"), Ok(Command::Limit { id: 2, speed: 500_000 }));
        assert!(parsed("https://e.com/a").unwrap_err().contains("ldm add"));
        assert!(parsed("stop now").unwrap_err().contains("'now'"));
        assert!(parsed("list --delete-file").is_err());
    }
}
