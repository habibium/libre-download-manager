//! Command line parsing. Reads no files and does not talk to the engine.

use std::ffi::OsString;
use std::path::PathBuf;

use ldm_ipc::types::{DownloadId, MediaFormat, Priority, QueueMove, WhenDone};
use lexopt::prelude::*;
use lexopt::{Error, Parser};

use crate::calendar;
use crate::help;
use crate::settings::{self, Key};
use crate::torrent::{self, Selection, is_magnet};

#[derive(Debug, PartialEq)]
pub enum Command {
    /// Nothing was asked for.
    Start,
    Help(Help),
    Version,
    Add(Box<Add>),
    Video(Box<Video>),
    Links(Box<Links>),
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
    Rename(DownloadId, String),
    Move(Vec<DownloadId>, PathBuf),
    Renew(DownloadId, NewLink),
    Unpack(Vec<DownloadId>),
    StartAt(Vec<DownloadId>, When),
    Queue(DownloadId, QueueMove),
    /// Without a value, these show how it is.
    Slow {
        on: Option<bool>,
        json: bool,
    },
    WhenDone {
        action: Option<WhenDone>,
        json: bool,
    },
    Clear,
    ShowSettings {
        key: Option<Key>,
        json: bool,
    },
    ChangeSetting(Key, String),
    Categories {
        json: bool,
    },
    ChangeCategory(String, CategoryChange),
    Logins {
        json: bool,
    },
    SaveLogin {
        host: String,
        user: Option<String>,
        password: Option<Text>,
    },
    RemoveLogin(String),
    ShowProxy {
        json: bool,
    },
    ChangeProxy {
        value: Option<Text>,
        except: Option<String>,
    },
    VideoTools {
        action: Tools,
        json: bool,
    },
    Stop,
    /// For the completion of the shells.
    Complete(Completion),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Help {
    Main,
    Add,
    Video,
    Links,
    Renew,
    Start,
    Settings,
    Category,
    Login,
    Proxy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    Ids,
    Categories,
    Logins,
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

#[derive(Debug, PartialEq)]
pub enum When {
    /// As soon as there is a place in the queue.
    Next,
    Now,
    /// Unix seconds.
    At(u64),
}

#[derive(Debug, PartialEq)]
pub enum NewLink {
    Link(String, Identity),
    FromBrowser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tools {
    Show,
    Install,
    Remove,
}

#[derive(Debug, Default, PartialEq)]
pub struct CategoryChange {
    pub name: Option<String>,
    pub folder: Option<String>,
    pub types: Option<Vec<String>>,
    pub removes: bool,
}

/// Whom a server sees.
#[derive(Debug, Default, PartialEq)]
pub struct Identity {
    pub headers: Vec<Text>,
    pub cookie: Option<Text>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
}

/// Where new downloads go, and when.
#[derive(Debug, Default, PartialEq)]
pub struct Placement {
    pub directory: Option<PathBuf>,
    /// Below the directory.
    pub folder: Option<String>,
    pub category: Option<String>,
    pub priority: Priority,
    pub limit: u64,
    /// Unix seconds.
    pub start_at: Option<u64>,
    pub now: bool,
    pub unpack: Option<bool>,
    pub paused: bool,
    /// Also what is in the list already.
    pub again: bool,
    pub follow: bool,
    pub json: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Add {
    pub urls: Vec<String>,
    /// Holds more of them, one per line.
    pub list: Option<Text>,
    pub output: Option<PathBuf>,
    pub identity: Identity,
    pub connections: Option<u32>,
    pub checksum: Option<String>,
    pub mirrors: Vec<String>,
    pub files: Option<Selection>,
    /// Brackets are no pattern.
    pub literal: bool,
    pub placement: Placement,
}

#[derive(Debug, Default, PartialEq)]
pub struct Video {
    pub pages: Vec<String>,
    /// What is missing comes from the settings.
    pub format: Option<MediaFormat>,
    pub quality: Option<Option<u32>>,
    pub subtitles: Option<Vec<String>>,
    pub lists: bool,
    pub items: Option<Selection>,
    pub cookies: Option<Text>,
    pub output: Option<PathBuf>,
    pub placement: Placement,
}

#[derive(Debug, Default, PartialEq)]
pub struct Links {
    pub page: String,
    pub types: Vec<String>,
    pub text: Option<String>,
    pub items: Option<Selection>,
    pub adds: bool,
    pub cookies: Option<Text>,
    pub placement: Placement,
}

/// An option value that may be kept off the command line.
#[derive(Debug, PartialEq)]
pub enum Text {
    Inline(String),
    File(PathBuf),
    Stdin,
}

/// The next argument, with the dashes of an option.
enum Word {
    Value(String),
    Option(String),
}

fn next(parser: &mut Parser) -> Result<Option<Word>, Error> {
    Ok(match parser.next()? {
        None => None,
        Some(Value(value)) => Some(Word::Value(value.string()?)),
        Some(Short(c)) => Some(Word::Option(format!("-{c}"))),
        Some(Long(name)) => Some(Word::Option(format!("--{name}"))),
    })
}

fn unknown(option: &str) -> Error {
    format!("invalid option '{option}'").into()
}

fn value(parser: &mut Parser) -> Result<String, Error> {
    parser.value()?.string()
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, Error> {
    let mut parser = Parser::from_args(args);
    let name = match parser.next()? {
        None => return Ok(Command::Start),
        Some(Short('h') | Long("help")) => return Ok(Command::Help(Help::Main)),
        Some(Short('V') | Long("version")) => return Ok(Command::Version),
        Some(Value(name)) => name.string()?,
        Some(other) => return Err(other.unexpected()),
    };
    match name.as_str() {
        "help" => Ok(Command::Help(Help::Main)),
        "add" => parse_add(parser),
        "video" => parse_video(parser),
        "links" => parse_links(parser),
        "list" | "ls" => parse_rest(parser, &["json"], |words, flags| {
            none(words)?;
            Ok(Command::List { json: flags.has("json") })
        }),
        "tui" => simple(parser, |words| Ok(Command::Tui(words.to_vec()))),
        "info" | "show" => parse_rest(parser, &["json"], |words, flags| match words {
            [word] => Ok(Command::Info { id: id(word)?, json: flags.has("json") }),
            _ => Err("usage: ldm info <id>".into()),
        }),
        "files" => parse_files(parser),
        "priority" => simple(parser, |words| match words {
            [ids @ .., level] if !ids.is_empty() => Ok(Command::Priority(self::ids(ids)?, priority(level)?)),
            _ => Err("usage: ldm priority <id>... high|normal|low".into()),
        }),
        "stats" => parse_stats(parser),
        "complete" => simple(parser, |words| match words {
            [what] if what == "ids" => Ok(Command::Complete(Completion::Ids)),
            [what] if what == "categories" => Ok(Command::Complete(Completion::Categories)),
            [what] if what == "logins" => Ok(Command::Complete(Completion::Logins)),
            _ => Err("usage: ldm complete ids|categories|logins".into()),
        }),
        "follow" => simple(parser, |words| Ok(Command::Follow(ids(words)?))),
        "pause" => simple(parser, |words| Ok(Command::Pause(targets(words)?))),
        "resume" => simple(parser, |words| Ok(Command::Resume(targets(words)?))),
        "cancel" => simple(parser, |words| Ok(Command::Cancel(targets(words)?))),
        "remove" | "rm" => parse_rest(parser, &["delete-file"], |words, flags| {
            if words == ["all"] {
                return Err(
                    "'remove' needs IDs. 'ldm cancel all' followed by 'ldm clear' empties the list".into()
                );
            }
            Ok(Command::Remove { ids: at_least_one(words)?, delete_file: flags.has("delete-file") })
        }),
        "limit" => simple(parser, |words| match words {
            [target, limit] => Ok(Command::Limit { id: id(target)?, speed: settings::speed(limit)? }),
            _ => Err("usage: ldm limit <id> <speed>".into()),
        }),
        "rename" => simple(parser, |words| match words {
            [target, name] => Ok(Command::Rename(id(target)?, name.clone())),
            _ => Err("usage: ldm rename <id> <name>. A name with spaces needs quotes".into()),
        }),
        "move" | "mv" => simple(parser, |words| match words {
            [ids @ .., folder] if !ids.is_empty() => Ok(Command::Move(self::ids(ids)?, folder.into())),
            _ => Err("usage: ldm move <id>... <folder>".into()),
        }),
        "renew" => parse_renew(parser),
        "unpack" => simple(parser, |words| Ok(Command::Unpack(at_least_one(words)?))),
        "start" => parse_start(parser),
        "queue" => simple(parser, |words| match words {
            [target, to] => Ok(Command::Queue(id(target)?, place(to)?)),
            _ => Err("usage: ldm queue <id> first|up|down|last".into()),
        }),
        "slow" => parse_rest(parser, &["json"], |words, flags| {
            let on = match words {
                [] => None,
                [word] => Some(settings::switch(word)?),
                _ => return Err("usage: ldm slow [on|off]".into()),
            };
            Ok(Command::Slow { on, json: flags.has("json") })
        }),
        "when-done" => parse_rest(parser, &["json"], |words, flags| {
            let action = match words {
                [] => None,
                [word] => Some(when_done(word)?),
                _ => return Err("usage: ldm when-done [sleep|shut-down|nothing]".into()),
            };
            Ok(Command::WhenDone { action, json: flags.has("json") })
        }),
        "settings" => with_help(parser, Help::Settings, &["json"], |words, flags| match words {
            [] => Ok(Command::ShowSettings { key: None, json: flags.has("json") }),
            _ if flags.has("json") => Err("--json shows all settings, so it takes no key".into()),
            [key] => Ok(Command::ShowSettings { key: Some(Key::parse(key)?), json: false }),
            [key, value] => Ok(Command::ChangeSetting(Key::parse(key)?, value.clone())),
            _ => Err("usage: ldm settings [<key> [<value>]]. A value with spaces needs quotes".into()),
        }),
        "category" | "categories" => parse_category(parser),
        "login" | "logins" => parse_login(parser),
        "proxy" => parse_proxy(parser),
        "video-tools" => parse_rest(parser, &["json"], |words, flags| {
            let action = match words {
                [] => Tools::Show,
                [word] if word == "install" || word == "update" => Tools::Install,
                [word] if word == "remove" => Tools::Remove,
                _ => return Err("usage: ldm video-tools [install|remove]".into()),
            };
            Ok(Command::VideoTools { action, json: flags.has("json") })
        }),
        "clear" => simple(parser, |words| none(words).map(|()| Command::Clear)),
        "stop" => simple(parser, |words| none(words).map(|()| Command::Stop)),
        url if url.contains("://") || is_magnet(url) => {
            Err("to download a link, use 'ldm add <link>'".into())
        }
        other => Err(format!("unknown command '{other}'. 'ldm --help' lists them").into()),
    }
}

impl Placement {
    /// Returns whether the option is one of these.
    fn takes(&mut self, option: &str, parser: &mut Parser) -> Result<bool, Error> {
        match option {
            "-d" | "--dir" => self.directory = Some(parser.value()?.into()),
            "--folder" => self.folder = Some(value(parser)?),
            "--category" => self.category = Some(value(parser)?),
            "-p" | "--priority" => self.priority = priority(&value(parser)?)?,
            "--limit" => self.limit = settings::speed(&value(parser)?)?,
            "--at" => self.start_at = Some(calendar::parse_moment(&value(parser)?, calendar::now())?),
            "--now" => self.now = true,
            "--unpack" => self.unpack = Some(true),
            "--no-unpack" => self.unpack = Some(false),
            "--paused" => self.paused = true,
            "--again" => self.again = true,
            "-f" | "--follow" => self.follow = true,
            "--json" => self.json = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn check(&self) -> Result<(), Error> {
        for (contradicts, message) in [
            (self.paused && self.follow, "--paused and --follow cannot be combined"),
            (self.json && self.follow, "--json and --follow cannot be combined"),
            (self.paused && self.start_at.is_some(), "--paused and --at cannot be combined"),
            (self.paused && self.now, "--paused and --now cannot be combined"),
            (self.now && self.start_at.is_some(), "--now and --at cannot be combined"),
        ] {
            if contradicts {
                return Err(message.into());
            }
        }
        Ok(())
    }
}

impl Identity {
    fn takes(&mut self, option: &str, parser: &mut Parser) -> Result<bool, Error> {
        match option {
            "-H" | "--header" => self.headers.push(text(value(parser)?)),
            "--cookie" => self.cookie = Some(text(value(parser)?)),
            "--referer" | "--referrer" => self.referer = Some(value(parser)?),
            "--user-agent" => self.user_agent = Some(value(parser)?),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn texts(&self) -> impl Iterator<Item = &Text> {
        self.headers.iter().chain(&self.cookie)
    }
}

fn parse_add(mut parser: Parser) -> Result<Command, Error> {
    let mut add = Add::default();
    while let Some(word) = next(&mut parser)? {
        let option = match word {
            Word::Value(url) => {
                add.urls.push(url);
                continue;
            }
            Word::Option(option) => option,
        };
        match option.as_str() {
            "-h" | "--help" => return Ok(Command::Help(Help::Add)),
            "-o" | "--output" => add.output = Some(parser.value()?.into()),
            "-c" | "--connections" => add.connections = Some(settings::number(&value(&mut parser)?)?),
            "-i" | "--from-file" => add.list = Some(file_or_stdin(parser.value()?)),
            "--checksum" => add.checksum = Some(torrent::checksum(&value(&mut parser)?)?),
            "--mirror" => add.mirrors.push(value(&mut parser)?),
            "--files" => add.files = Some(Selection::parse(&value(&mut parser)?)?),
            "--literal" => add.literal = true,
            option => {
                if !add.placement.takes(option, &mut parser)? && !add.identity.takes(option, &mut parser)? {
                    return Err(unknown(option));
                }
            }
        }
    }
    if add.urls.is_empty() && add.list.is_none() {
        return Err("no link given. 'ldm add --help' shows the options".into());
    }
    if add.urls.len() + usize::from(add.list.is_some()) > 1
        && let Some(message) = add.wants_single()
    {
        return Err(message.into());
    }
    add.placement.check()?;
    only_one_reads_stdin(add.identity.texts().chain(&add.list))?;
    Ok(Command::Add(Box::new(add)))
}

impl Add {
    /// What only makes sense for one link.
    pub fn wants_single(&self) -> Option<&'static str> {
        let single = [
            (self.output.is_some(), "--output works with a single link; use --dir for several"),
            (self.checksum.is_some(), "--checksum works with a single link"),
            (!self.mirrors.is_empty(), "--mirror works with a single link"),
            (self.files.is_some(), "--files works with a single torrent"),
        ];
        single.into_iter().find(|(given, _)| *given).map(|(_, message)| message)
    }
}

fn parse_video(mut parser: Parser) -> Result<Command, Error> {
    let mut video = Video::default();
    let set_format = |known: &mut Option<MediaFormat>, format: MediaFormat| match known.replace(format) {
        Some(other) if other != format => {
            Err(Error::from("--audio, --mp3 and --compatible cannot be combined"))
        }
        _ => Ok(()),
    };
    while let Some(word) = next(&mut parser)? {
        let option = match word {
            Word::Value(page) => {
                video.pages.push(page);
                continue;
            }
            Word::Option(option) => option,
        };
        match option.as_str() {
            "-h" | "--help" => return Ok(Command::Help(Help::Video)),
            "-q" | "--quality" => video.quality = Some(settings::quality(&value(&mut parser)?)?),
            "--audio" => set_format(&mut video.format, MediaFormat::Audio)?,
            "--mp3" => set_format(&mut video.format, MediaFormat::Mp3)?,
            "--compatible" => set_format(&mut video.format, MediaFormat::Compatible)?,
            "--subs" => video.subtitles = Some(settings::languages(&value(&mut parser)?)?),
            "--list" => video.lists = true,
            "--items" => video.items = Some(Selection::parse(&value(&mut parser)?)?),
            "--cookies" => video.cookies = Some(file_or_stdin(parser.value()?)),
            "-o" | "--output" => video.output = Some(parser.value()?.into()),
            option => {
                if !video.placement.takes(option, &mut parser)? {
                    return Err(unknown(option));
                }
            }
        }
    }
    if video.pages.is_empty() {
        return Err("no page given. 'ldm video --help' shows the options".into());
    }
    if video.pages.len() > 1 && video.output.is_some() {
        return Err("--output works with a single video; use --dir for several".into());
    }
    if video.pages.len() > 1 && video.items.is_some() {
        return Err("--items works with a single playlist".into());
    }
    if video.quality.is_some() && matches!(video.format, Some(MediaFormat::Audio | MediaFormat::Mp3)) {
        return Err("sound has no --quality".into());
    }
    video.placement.check()?;
    Ok(Command::Video(Box::new(video)))
}

fn parse_links(mut parser: Parser) -> Result<Command, Error> {
    let mut links = Links::default();
    let mut pages = Vec::new();
    while let Some(word) = next(&mut parser)? {
        let option = match word {
            Word::Value(page) => {
                pages.push(page);
                continue;
            }
            Word::Option(option) => option,
        };
        match option.as_str() {
            "-h" | "--help" => return Ok(Command::Help(Help::Links)),
            "-t" | "--type" => links.types.extend(split(&value(&mut parser)?)),
            "-m" | "--match" => links.text = Some(value(&mut parser)?),
            "--items" => links.items = Some(Selection::parse(&value(&mut parser)?)?),
            "--add" => links.adds = true,
            "--cookies" => links.cookies = Some(file_or_stdin(parser.value()?)),
            option => {
                if !links.placement.takes(option, &mut parser)? {
                    return Err(unknown(option));
                }
            }
        }
    }
    links.page = match pages.pop() {
        Some(page) if pages.is_empty() => page,
        _ => return Err("usage: ldm links <page>. 'ldm links --help' shows the options".into()),
    };
    let only_json = Placement { json: links.placement.json, ..Placement::default() };
    if !links.adds && links.placement != only_json {
        return Err("without --add, nothing is downloaded, so there is no place or time for it".into());
    }
    links.placement.check()?;
    Ok(Command::Links(Box::new(links)))
}

fn parse_renew(mut parser: Parser) -> Result<Command, Error> {
    let (mut words, mut identity, mut from_browser) = (Vec::new(), Identity::default(), false);
    while let Some(word) = next(&mut parser)? {
        match word {
            Word::Value(word) => words.push(word),
            Word::Option(option) => match option.as_str() {
                "-h" | "--help" => return Ok(Command::Help(Help::Renew)),
                "--from-browser" => from_browser = true,
                option if identity.takes(option, &mut parser)? => {}
                option => return Err(unknown(option)),
            },
        }
    }
    only_one_reads_stdin(identity.texts())?;
    match words.as_slice() {
        [target] if from_browser && identity == Identity::default() => {
            Ok(Command::Renew(id(target)?, NewLink::FromBrowser))
        }
        [target, link] if !from_browser => {
            Ok(Command::Renew(id(target)?, NewLink::Link(link.clone(), identity)))
        }
        _ => Err("usage: ldm renew <id> <link>, or ldm renew <id> --from-browser".into()),
    }
}

fn parse_start(mut parser: Parser) -> Result<Command, Error> {
    let (mut words, mut when) = (Vec::new(), None);
    while let Some(word) = next(&mut parser)? {
        let chosen = match word {
            Word::Value(word) => {
                words.push(word);
                continue;
            }
            Word::Option(option) => match option.as_str() {
                "-h" | "--help" => return Ok(Command::Help(Help::Start)),
                "--now" => When::Now,
                "--at" => When::At(calendar::parse_moment(&value(&mut parser)?, calendar::now())?),
                option => return Err(unknown(option)),
            },
        };
        if when.replace(chosen).is_some() {
            return Err("--now and --at cannot be combined".into());
        }
    }
    Ok(Command::StartAt(at_least_one(&words)?, when.unwrap_or(When::Next)))
}

fn parse_category(mut parser: Parser) -> Result<Command, Error> {
    let (mut words, mut change, mut json) = (Vec::new(), CategoryChange::default(), false);
    while let Some(word) = next(&mut parser)? {
        match word {
            Word::Value(word) => words.push(word),
            Word::Option(option) => match option.as_str() {
                "-h" | "--help" => return Ok(Command::Help(Help::Category)),
                "--name" => change.name = Some(value(&mut parser)?),
                "--folder" => change.folder = Some(value(&mut parser)?),
                "--types" => change.types = Some(split(&value(&mut parser)?)),
                "--remove" => change.removes = true,
                "--json" => json = true,
                option => return Err(unknown(option)),
            },
        }
    }
    let changes = change != CategoryChange::default();
    if change.removes && change != (CategoryChange { removes: true, ..CategoryChange::default() }) {
        return Err("--remove cannot be combined with other changes".into());
    }
    match words.as_slice() {
        [] if !changes => Ok(Command::Categories { json }),
        [name] if changes && !json => Ok(Command::ChangeCategory(name.clone(), change)),
        _ => Err("usage: ldm category [<name> --types mp4,mkv | --folder <name> | --name <name> | --remove]"
            .into()),
    }
}

fn parse_login(mut parser: Parser) -> Result<Command, Error> {
    let (mut words, mut user, mut password) = (Vec::new(), None, None);
    let (mut removes, mut json) = (false, false);
    while let Some(word) = next(&mut parser)? {
        match word {
            Word::Value(word) => words.push(word),
            Word::Option(option) => match option.as_str() {
                "-h" | "--help" => return Ok(Command::Help(Help::Login)),
                "-u" | "--user" => user = Some(value(&mut parser)?),
                "--password-file" => password = Some(file_or_stdin(parser.value()?)),
                "--password" => {
                    return Err("others can see the command line. Leave --password out to be asked for it, \
                                or use --password-file"
                        .into());
                }
                "--remove" => removes = true,
                "--json" => json = true,
                option => return Err(unknown(option)),
            },
        }
    }
    let saves = user.is_some() || password.is_some();
    match words.as_slice() {
        [] if !saves && !removes => Ok(Command::Logins { json }),
        [host] if removes && !saves && !json => Ok(Command::RemoveLogin(host.clone())),
        [host] if !removes && !json => Ok(Command::SaveLogin { host: host.clone(), user, password }),
        _ => Err("usage: ldm login [<host> [--user <name>] | <host> --remove]".into()),
    }
}

fn parse_proxy(mut parser: Parser) -> Result<Command, Error> {
    let (mut words, mut except, mut json) = (Vec::new(), None, false);
    while let Some(word) = next(&mut parser)? {
        match word {
            Word::Value(word) => words.push(word),
            Word::Option(option) => match option.as_str() {
                "-h" | "--help" => return Ok(Command::Help(Help::Proxy)),
                "--except" => except = Some(value(&mut parser)?),
                "--json" => json = true,
                option => return Err(unknown(option)),
            },
        }
    }
    match words.as_slice() {
        [] if except.is_none() => Ok(Command::ShowProxy { json }),
        [] if !json => Ok(Command::ChangeProxy { value: None, except }),
        [value] if !json => Ok(Command::ChangeProxy { value: Some(text(value.clone())), except }),
        _ => Err("usage: ldm proxy [system|none|<address>] [--except <names>]".into()),
    }
}

fn parse_files(mut parser: Parser) -> Result<Command, Error> {
    let (mut words, mut select, mut json) = (Vec::new(), None, false);
    while let Some(word) = next(&mut parser)? {
        match word {
            Word::Value(word) => words.push(word),
            Word::Option(option) => match option.as_str() {
                "-h" | "--help" => return Ok(Command::Help(Help::Main)),
                "--select" => select = Some(Selection::parse(&value(&mut parser)?)?),
                "--json" => json = true,
                option => return Err(unknown(option)),
            },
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
    while let Some(word) = next(&mut parser)? {
        match word {
            Word::Value(word) => none(&[word])?,
            Word::Option(option) => match option.as_str() {
                "-h" | "--help" => return Ok(Command::Help(Help::Main)),
                "--days" => days = settings::number(&value(&mut parser)?)?,
                "--json" => json = true,
                option => return Err(unknown(option)),
            },
        }
    }
    if !(1..=31).contains(&days) {
        return Err("--days takes a number from 1 to 31".into());
    }
    Ok(Command::Stats { days: days as usize, json })
}

struct Flags(Vec<String>);

impl Flags {
    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|flag| flag == name)
    }
}

fn simple(parser: Parser, build: impl FnOnce(&[String]) -> Result<Command, Error>) -> Result<Command, Error> {
    parse_rest(parser, &[], |words, _| build(words))
}

fn parse_rest(
    parser: Parser,
    flags: &[&str],
    build: impl FnOnce(&[String], Flags) -> Result<Command, Error>,
) -> Result<Command, Error> {
    with_help(parser, Help::Main, flags, build)
}

/// Collects positional arguments and options without a value.
fn with_help(
    mut parser: Parser,
    help: Help,
    flags: &[&str],
    build: impl FnOnce(&[String], Flags) -> Result<Command, Error>,
) -> Result<Command, Error> {
    let mut words = Vec::new();
    let mut given = Vec::new();
    while let Some(arg) = parser.next()? {
        match arg {
            Value(word) => words.push(word.string()?),
            Short('h') | Long("help") => return Ok(Command::Help(help)),
            Long(name) if flags.contains(&name) => given.push(name.to_owned()),
            _ => return Err(arg.unexpected()),
        }
    }
    build(&words, Flags(given))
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

fn priority(word: &str) -> Result<Priority, Error> {
    match word.to_ascii_lowercase().as_str() {
        "high" => Ok(Priority::High),
        "normal" => Ok(Priority::Normal),
        "low" => Ok(Priority::Low),
        _ => Err(format!("'{word}' is not a priority. Use high, normal or low").into()),
    }
}

fn place(word: &str) -> Result<QueueMove, Error> {
    match word.to_ascii_lowercase().as_str() {
        "first" | "top" => Ok(QueueMove::First),
        "up" => Ok(QueueMove::Earlier),
        "down" => Ok(QueueMove::Later),
        "last" | "end" => Ok(QueueMove::Last),
        _ => Err(format!("'{word}' is no place in the queue. Use first, up, down or last").into()),
    }
}

fn when_done(word: &str) -> Result<WhenDone, Error> {
    match word.to_ascii_lowercase().as_str() {
        "nothing" | "off" => Ok(WhenDone::Nothing),
        "sleep" => Ok(WhenDone::Sleep),
        "shut-down" | "shutdown" => Ok(WhenDone::ShutDown),
        _ => Err(format!("'{word}' is not possible. Use sleep, shut-down or nothing").into()),
    }
}

fn split(value: &str) -> Vec<String> {
    let words = value.split([',', ' ']).filter(|word| !word.is_empty());
    words.map(str::to_owned).collect()
}

fn text(value: String) -> Text {
    match value.strip_prefix('@') {
        Some("-") => Text::Stdin,
        Some(path) => Text::File(path.into()),
        None => Text::Inline(value),
    }
}

fn file_or_stdin(name: OsString) -> Text {
    if name == "-" { Text::Stdin } else { Text::File(name.into()) }
}

fn only_one_reads_stdin<'a>(texts: impl Iterator<Item = &'a Text>) -> Result<(), Error> {
    if texts.filter(|text| **text == Text::Stdin).count() > 1 {
        return Err("only one option can read standard input".into());
    }
    Ok(())
}

impl Help {
    pub fn text(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Main => help::MAIN.into(),
            Self::Add => help::ADD.into(),
            Self::Video => help::VIDEO.into(),
            Self::Links => help::LINKS.into(),
            Self::Renew => help::RENEW.into(),
            Self::Start => help::START.into(),
            Self::Settings => help::settings().into(),
            Self::Category => help::CATEGORY.into(),
            Self::Login => help::LOGIN.into(),
            Self::Proxy => help::PROXY.into(),
        }
    }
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
             --mirror https://n.com/a --files 2-3 --folder Things --category video --no-unpack \
             --again --literal --now");
        assert_eq!(
            parsed,
            Add {
                urls: vec!["https://e.com/a".into()],
                list: None,
                output: Some("b.iso".into()),
                identity: Identity {
                    headers: vec![Text::Inline("Accept:*/*".into()), Text::File("secret".into())],
                    cookie: Some(Text::Stdin),
                    referer: Some("https://e.com".into()),
                    user_agent: Some("UA".into()),
                },
                connections: Some(4),
                checksum: Some("md5:00112233445566778899aabbccddeeff".into()),
                mirrors: vec!["https://m.com/a".into(), "https://n.com/a".into()],
                files: Some(Selection::parse("2-3").unwrap()),
                literal: true,
                placement: Placement {
                    directory: Some("iso".into()),
                    folder: Some("Things".into()),
                    category: Some("video".into()),
                    priority: Priority::High,
                    limit: 1_500_000,
                    start_at: None,
                    now: true,
                    unpack: Some(false),
                    paused: false,
                    again: true,
                    follow: true,
                    json: false,
                },
            }
        );
        assert!(add("add a --at +2h").placement.start_at.unwrap() > calendar::now());
    }

    #[test]
    fn add_rejects_contradictions() {
        assert!(parsed("add").unwrap_err().contains("no link"));
        assert!(parsed("add a b -o c").unwrap_err().contains("--output"));
        assert!(parsed("add a --paused -f").unwrap_err().contains("--paused"));
        assert!(parsed("add a --paused --at 02:00").unwrap_err().contains("--at"));
        assert!(parsed("add a --now --at 02:00").unwrap_err().contains("--now"));
        assert!(parsed("add a --at soon").unwrap_err().contains("is not a time"));
        assert!(parsed("add a --cookie @- -H @-").unwrap_err().contains("standard input"));
        assert!(parsed("add a --limit fast").unwrap_err().contains("not a speed"));
        assert!(parsed("add a --bogus").unwrap_err().contains("'--bogus'"));
        assert!(parsed("add a --d x").is_err());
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
    fn videos() {
        let video = |line: &str| match parsed(line) {
            Ok(Command::Video(video)) => *video,
            other => panic!("{line}: {other:?}"),
        };
        let parsed_video =
            video("video https://v.example/1 -q 1080p --subs en,bn --compatible --items 1-5,8 -d v");
        assert_eq!(parsed_video.pages, ["https://v.example/1"]);
        assert_eq!(parsed_video.quality, Some(Some(1080)));
        assert_eq!(parsed_video.format, Some(MediaFormat::Compatible));
        assert_eq!(parsed_video.subtitles.unwrap(), ["en", "bn"]);
        assert_eq!(parsed_video.placement.directory, Some("v".into()));
        assert_eq!(video("video a --quality best").quality, Some(None));
        assert_eq!(video("video a --subs none").subtitles, Some(Vec::new()));
        assert_eq!(video("video a --mp3 --mp3").format, Some(MediaFormat::Mp3));
        assert!(parsed("video").unwrap_err().contains("no page"));
        assert!(parsed("video a --audio --mp3").unwrap_err().contains("cannot be combined"));
        assert!(parsed("video a --audio -q 720").unwrap_err().contains("--quality"));
        assert!(parsed("video a b --items 1").unwrap_err().contains("--items"));
        assert!(parsed("video a b -o c").unwrap_err().contains("--output"));
        assert!(parsed("video a -q good").unwrap_err().contains("not a quality"));
    }

    #[test]
    fn links_of_a_page() {
        match parsed("links https://e.com --type video,document -t torrent --match talk --add --folder F") {
            Ok(Command::Links(links)) => {
                assert_eq!(links.types, ["video", "document", "torrent"]);
                assert_eq!((links.text.as_deref(), links.adds), (Some("talk"), true));
                assert_eq!(links.placement.folder.as_deref(), Some("F"));
            }
            other => panic!("{other:?}"),
        }
        assert!(parsed("links a --folder F").unwrap_err().contains("without --add"));
        assert!(parsed("links a --json").is_ok());
        assert!(parsed("links a b").unwrap_err().contains("usage"));
    }

    #[test]
    fn plans() {
        assert_eq!(parsed("start 3 4"), Ok(Command::StartAt(vec![3, 4], When::Next)));
        assert_eq!(parsed("start 3 --now"), Ok(Command::StartAt(vec![3], When::Now)));
        assert!(matches!(parsed("start 3 --at +1h"), Ok(Command::StartAt(_, When::At(_)))));
        assert!(parsed("start 3 --now --at 02:00").unwrap_err().contains("cannot be combined"));
        assert!(parsed("start").unwrap_err().contains("no download ID"));
        assert_eq!(parsed("queue 3 up"), Ok(Command::Queue(3, QueueMove::Earlier)));
        assert!(parsed("queue 3 left").unwrap_err().contains("first, up, down or last"));
        assert_eq!(parsed("slow"), Ok(Command::Slow { on: None, json: false }));
        assert_eq!(parsed("slow on"), Ok(Command::Slow { on: Some(true), json: false }));
        let when_done = |action, json| Ok(Command::WhenDone { action, json });
        assert_eq!(parsed("when-done shut-down"), when_done(Some(WhenDone::ShutDown), false));
        assert_eq!(parsed("when-done --json"), when_done(None, true));
        assert!(parsed("when-done explode").unwrap_err().contains("sleep, shut-down or nothing"));
    }

    #[test]
    fn changes_of_a_single_download() {
        assert_eq!(parsed("rename 3 b.iso"), Ok(Command::Rename(3, "b.iso".into())));
        assert_eq!(parsed("move 3 4 /data"), Ok(Command::Move(vec![3, 4], "/data".into())));
        assert!(parsed("move 3").unwrap_err().contains("usage"));
        assert_eq!(parsed("unpack 3"), Ok(Command::Unpack(vec![3])));
        assert_eq!(parsed("renew 3 --from-browser"), Ok(Command::Renew(3, NewLink::FromBrowser)));
        let identity = Identity { cookie: Some(Text::File("c".into())), ..Identity::default() };
        let link = NewLink::Link("https://e.com/a".into(), identity);
        assert_eq!(parsed("renew 3 https://e.com/a --cookie @c"), Ok(Command::Renew(3, link)));
        assert!(parsed("renew 3").unwrap_err().contains("--from-browser"));
        assert!(parsed("renew 3 a --from-browser").unwrap_err().contains("usage"));
    }

    #[test]
    fn categories_logins_and_proxies() {
        assert_eq!(parsed("category --json"), Ok(Command::Categories { json: true }));
        let change =
            CategoryChange { types: Some(vec!["a".into(), "b".into()]), ..CategoryChange::default() };
        assert_eq!(parsed("category books --types a,b"), Ok(Command::ChangeCategory("books".into(), change)));
        assert!(parsed("category books").unwrap_err().contains("usage"));
        assert!(parsed("category books --remove --name x").unwrap_err().contains("--remove"));

        assert_eq!(parsed("login"), Ok(Command::Logins { json: false }));
        assert_eq!(parsed("login e.com --remove"), Ok(Command::RemoveLogin("e.com".into())));
        let save = Command::SaveLogin {
            host: "e.com".into(),
            user: Some("ada".into()),
            password: Some(Text::Stdin),
        };
        assert_eq!(parsed("login e.com -u ada --password-file -"), Ok(save));
        let error = parsed("login e.com --password=topsecret").unwrap_err();
        assert!(error.contains("--password-file") && !error.contains("topsecret"), "{error}");

        assert_eq!(parsed("proxy"), Ok(Command::ShowProxy { json: false }));
        let change = |value: Option<Text>, except: Option<&str>| {
            Ok(Command::ChangeProxy { value, except: except.map(str::to_owned) })
        };
        assert_eq!(parsed("proxy none"), change(Some(Text::Inline("none".into())), None));
        assert_eq!(
            parsed("proxy @p.txt --except a,b"),
            change(Some(Text::File("p.txt".into())), Some("a,b"))
        );
        assert_eq!(parsed("proxy --except local"), change(None, Some("local")));

        let tools = |action, json| Ok(Command::VideoTools { action, json });
        assert_eq!(parsed("video-tools"), tools(Tools::Show, false));
        assert_eq!(parsed("video-tools install"), tools(Tools::Install, false));
        assert!(parsed("video-tools eat").unwrap_err().contains("usage"));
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
        assert_eq!(
            parsed("settings connections 16"),
            Ok(Command::ChangeSetting(Key::Connections, "16".into()))
        );
        assert!(parsed("settings colour").unwrap_err().contains("ldm settings --help"));
        assert!(parsed("settings slow-hours mon-fri 09:00-17:00").unwrap_err().contains("quotes"));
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
        assert!(parsed("stats 3").unwrap_err().contains("'3'"));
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
        assert_eq!(parsed("help"), Ok(Command::Help(Help::Main)));
        assert_eq!(parsed("tui https://e.com/a"), Ok(Command::Tui(vec!["https://e.com/a".into()])));
        assert_eq!(parsed("pause --help"), Ok(Command::Help(Help::Main)));
        assert_eq!(parsed("add -h"), Ok(Command::Help(Help::Add)));
        assert_eq!(parsed("proxy --help"), Ok(Command::Help(Help::Proxy)));
        assert_eq!(parsed("settings --help"), Ok(Command::Help(Help::Settings)));
        assert_eq!(parsed("-V"), Ok(Command::Version));
        assert_eq!(parsed("list --json"), Ok(Command::List { json: true }));
        assert_eq!(parsed("limit 2 500k"), Ok(Command::Limit { id: 2, speed: 500_000 }));
        assert!(parsed("https://e.com/a").unwrap_err().contains("ldm add"));
        assert!(parsed("stop now").unwrap_err().contains("'now'"));
        assert!(parsed("list --delete-file").is_err());
    }
}
