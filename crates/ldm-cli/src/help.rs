//! What `--help` prints. A test compares it with the completions of the shells.

use crate::output::wrap;
use crate::settings::GROUPS;

pub const MAIN: &str = "\
Download manager for the terminal.

Usage: ldm                      Open the full screen, if this is a terminal
       ldm <command> [options]
       ldm <command> --help     More about add, video, links, renew, start, settings,
                                category, login and proxy

Commands:
  add <link>...             Start downloading, also from links with a pattern such as
                            'https://example.com/[001-120].jpg'
  video <page>...           Get a video, or its sound, from a web page
  links <page>              Show what a web page leads to, and add it with --add

  list                      Show all downloads
      --json                Print them as JSON
  tui [<link>...]           Open the full screen, with a form for these links
  follow [<id>...]          Show live progress until the downloads finish;
                            without an ID, of everything that is running
  info <id>                 Show speed, parts, sources and dates of a download
      --json                Print them as JSON
  stats                     Show how much was downloaded, day by day
      --days <n>            For so many days, 7 by default and 31 at most
      --json                Print the numbers as JSON

  pause <id>...|all         Pause
  resume <id>...|all        Continue paused downloads. With an ID also retries failed
                            and restarts cancelled ones
  cancel <id>...|all        Stop and delete the partial data
  remove <id>...            Drop from the list, including partial data
      --delete-file         Also delete the finished file
  clear                     Drop completed, failed and cancelled downloads from the list
  rename <id> <name>        Give the file another name, finished or not
  move <id>... <folder>     Move the file to another folder, finished or not
  renew <id> <link>         Go on with a new link after the old one has expired
      --from-browser        Take it from the next click on the download in the browser
  unpack <id>...            Unpack a finished archive into a folder next to it
  files <id>|<torrent>      List the files of a torrent. Before it is added, give its
                            magnet link or .torrent file
      --select <numbers>    Choose what to download, such as 1,3-5 or all
      --json                Print them as JSON

  start <id>...             Start as soon as there is a place, whatever was planned
      --at <time>           Not before this time, such as 02:00 or 'mon 02:00'
      --now                 At once, also outside of the hours for downloads
  queue <id> first|up|down|last
                            Change the place among waiting downloads
  priority <id>... high|normal|low
                            High ones start first and get more of a limited speed
  limit <id> <speed>        Limit one download: 500k, 1.5M or 'unlimited'
  slow [on|off]             Switch to the lower limit for all, or show how it is
  when-done [sleep|shut-down|nothing]
                            What the computer does once when everything is done

  settings [<key> [<value>]]
                            Show or change a setting. Without a key, list them all
      --json                Print them as JSON
  category [<name>]         Show the categories, or change one
  login [<host>]            Show the saved logins, or save one
  proxy [system|none|<address>]
                            Show or change the proxy
  video-tools [install|remove]
                            Show, get or delete the programs that videos need
  stop                      Stop the background engine. Unfinished downloads continue
                            the next time it runs

Options:
  -h, --help                Show this help
  -V, --version             Show the version

Downloads run in a background engine that starts when needed, so they continue after
this command ends.

Exit status: 0 success, 1 something failed, 2 wrong usage.
";

pub const ADD: &str = "\
Start downloading one or more files.

Usage: ldm add <link>... [options]

A link starts with http, https, ftp, ftps or magnet. The name of a local .torrent file
works too. A pattern stands for many links; quotes keep the shell away from it:
  '[001-120]'  numbers       '[1-9:2]'  every second one
  '[a-f]'      letters       '{jpg,png}'  words

Options:
  -d, --dir <directory>     Where to save. Default: the 'download-dir' setting
  -o, --output <name>       File name, for a single link. May include a directory
      --folder <name>       Put them into a folder with this name in there
      --category <name>     Treat them as videos, music and so on, whatever their names
                            say. 'ldm category' lists what there is
  -i, --from-file <file>    Add the links in this file, one per line. '-' reads
                            standard input
      --literal             Brackets in a link are no pattern
      --again               Add it even while it is still being loaded
      --at <time>           Do not start before this time: 02:00, 'mon 02:00',
                            '2026-12-31 18:00' or +2h
      --now                 Start at once, also outside of the hours for downloads
      --unpack              Unpack archives when they are complete
      --no-unpack           Do not, although the 'unpack' setting is on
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

Other users of this computer can see the command line. To keep a header or cookie
secret, read it from a file with '--cookie @FILE' or '--header @FILE' (one header per
line). '@-' reads standard input.
";

pub const VIDEO: &str = "\
Get videos, or their sound, from web pages.

Usage: ldm video <page>... [options]

Works with more than a thousand sites, through yt-dlp. 'ldm video-tools' shows whether
the programs for that are there. A playlist or channel becomes a folder with its videos.

Options:
  -q, --quality <lines>     best, or at most so many lines, such as 1080 or 720.
                            Default: the 'video-quality' setting
      --compatible          An MP4 that plays everywhere, also on televisions
      --audio               Only the sound, as the site has it
      --mp3                 Only the sound, as MP3
      --subs <languages>    Subtitles to put into the file, such as en,bn, or none
      --list                Show qualities, sizes and subtitles, and download nothing
      --items <numbers>     Which videos of a playlist, such as 1-5,8. '--list' shows
                            the numbers
      --cookies <file>      The login of your browser, for sites that want one: a
                            cookies.txt as extensions for browsers write it
  -d, --dir <directory>     Where to save. Default: the 'download-dir' setting
  -o, --output <name>       File name, for a single video. May include a directory
      --folder <name>       Name of a folder in there. For a playlist, its title
      --category <name>     Count as this category
      --again               Add it even while it is still being loaded
      --at <time>           Do not start before this time, such as 02:00
      --now                 Start at once, also outside of the hours for downloads
  -p, --priority <level>    high, normal or low
      --limit <speed>       Speed limit, such as 500k or 1.5M
      --paused              Add without starting
  -f, --follow              Show progress until the videos are complete
      --json                Print what was added, or with --list what is there, as JSON
  -h, --help                Show this help
";

pub const LINKS: &str = "\
Show what a web page leads to: files, torrents, pictures and videos. Works for folders
on an FTP server, too.

Usage: ldm links <page> [options]
       ldm links <page> --add [options]

Options:
  -t, --type <types>        Only these, such as video,document. Categories are possible
                            ('ldm category' lists them), and torrent, file, page, all.
                            Without it, links to other pages are left out
  -m, --match <text>        Only those with this text in their address or name
      --items <numbers>     Only these, such as 1-5,8
      --cookies <file>      The login of your browser, for sites that want one: a
                            cookies.txt as extensions for browsers write it
      --json                Print the links as JSON
  -h, --help                Show this help

Options with --add:
      --add                 Download them, into a folder with the name of the page
      --folder <name>       Another name for this folder
  -d, --dir <directory>     Where to save. Default: the 'download-dir' setting
      --category <name>     Count as this category
      --again               Add it even while it is still being loaded
      --at <time>           Do not start before this time, such as 02:00
      --now                 Start at once, also outside of the hours for downloads
      --unpack              Unpack archives when they are complete
      --no-unpack           Do not, although the 'unpack' setting is on
  -p, --priority <level>    high, normal or low
      --limit <speed>       Speed limit for each, such as 500k or 1.5M
      --paused              Add without starting
  -f, --follow              Show progress until the downloads finish
";

pub const RENEW: &str = "\
Go on with a new link after the old one has expired.

Usage: ldm renew <id> <link> [options]
       ldm renew <id> --from-browser

Many sites hand out links that work for a while only. With a new one, the download goes
on where it was, if it leads to the same file.

Options:
      --from-browser        Open the page of the download. Click it there again within
                            ten minutes, and the extension passes on the new link
  -H, --header <header>     Extra request header 'Name: value'. Can be repeated
      --cookie <cookies>    Cookies as 'name=value; name2=value2'
      --referer <url>       Address of the page that links to the file
      --user-agent <text>   Browser identification to send
  -h, --help                Show this help

'--cookie @FILE' and '--header @FILE' read from a file, which keeps them off the command
line. '@-' reads standard input.
";

pub const START: &str = "\
Decide when downloads start.

Usage: ldm start <id>...              As soon as there is a place, whatever was planned
       ldm start <id>... --at <time>  Not before this time
       ldm start <id>... --now        At once, also outside of the hours for downloads

A time can be 02:00, 'tomorrow 18:30', 'mon 02:00', '2026-12-31 18:00', or +2h and +90m
from now on. What is running stops until then and keeps its progress. This computer has
to be awake at that time; if it is not, the download starts as soon as it is.
";

pub const CATEGORY: &str = "\
Show or change the categories, which come from the end of a file name.

Usage: ldm category                        Show them
       ldm category <name> [options]       Change one, or make a new one

Options:
      --types <types>       What belongs to it, such as mp4,mkv,webm. Other categories
                            lose these types
      --folder <folder>     Where it goes with the 'sort-into-folders' setting: a name
                            in the download folder, or a full path
      --name <name>         Call it something else
      --remove              Delete it. The files stay
      --json                Print the categories as JSON
  -h, --help                Show this help

'ldm settings sort-into-folders on' puts new downloads into the folders.
";

pub const LOGIN: &str = "\
Show or change names and passwords for servers, for HTTP and FTP.

Usage: ldm login                           Show for which servers there is one
       ldm login <host> [options]          Save one. Asks for name and password
       ldm login <host> --remove           Delete it

Options:
  -u, --user <name>         The name, so that only the password is asked for
      --password-file <file>
                            Read the password from the first line of this file. '-'
                            reads standard input
      --remove              Delete the login for this server
      --json                Print the list as JSON, without passwords
  -h, --help                Show this help

The engine sends a login only to this server, and only when it asks for one. For sites
that you log into with the browser, use the browser extension instead.
";

pub const PROXY: &str = "\
Show or change how downloads reach the internet.

Usage: ldm proxy                           Show it
       ldm proxy system                    What the system or the environment says
       ldm proxy none                      Directly
       ldm proxy <address>                 http://, https://, socks5:// or socks5h://,
                                           such as socks5h://127.0.0.1:1080

Options:
      --except <names>      What is reached without the proxy, with a comma between:
                            names with all below them, addresses, networks such as
                            10.0.0.0/8, and 'local', or none
      --json                Print it as JSON, without the password
  -h, --help                Show this help

'local' stands for the network around this computer: names without a dot, .local names
and private addresses. It is there from the beginning. Without it, even the router and
computers next to this one are reached through the proxy.

With socks5h, the proxy also looks up the names of servers. If it wants a password,
write 'socks5h://name@host:1080' and you are asked for it, or read the whole address
from a file with 'ldm proxy @FILE'. On the command line, others could see it.
";

pub fn settings() -> String {
    const INDENT: usize = 21;
    let mut text = String::from(
        "\
Show or change the settings.

Usage: ldm settings                  Show all
       ldm settings <key>            Show one
       ldm settings <key> <value>    Change it. 'default' takes the first value again

Options:
      --json                Print all of them as JSON
  -h, --help                Show this help

'on' and 'off' switch what is described as a sentence.
",
    );
    for (title, keys) in GROUPS {
        text.push_str(&format!("\n{title}\n"));
        for key in keys {
            for (index, line) in wrap(key.help(), 88 - INDENT).iter().enumerate() {
                let name = if index == 0 { key.name() } else { "" };
                text.push_str(&format!("  {name:<18} {line}\n"));
            }
        }
    }
    text.push_str("\n'ldm category' and 'ldm login' show and change what is no single value.\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::width;
    use crate::settings::Key;

    const COMMANDS: [&str; 9] = [MAIN, ADD, VIDEO, LINKS, RENEW, START, CATEGORY, LOGIN, PROXY];

    #[test]
    fn lines_fit_a_usual_window() {
        for text in COMMANDS.map(str::to_owned).into_iter().chain([settings()]) {
            let long = text.lines().find(|line| width(line) > 88);
            assert_eq!(long, None);
            assert!(text.ends_with('\n'));
        }
    }

    #[test]
    fn the_shells_complete_everything_in_the_help() {
        let shells = [
            ("bash", include_str!("../completions/ldm.bash"), "--"),
            ("zsh", include_str!("../completions/_ldm"), "--"),
            ("fish", include_str!("../completions/ldm.fish"), "-l "),
        ];
        let is_name = |c: char| c.is_ascii_lowercase() || c == '-';
        let commands = MAIN.split("Commands:").nth(1).unwrap().split("Options:").next().unwrap();
        let commands = commands.lines().filter_map(|line| line.strip_prefix("  "));
        let commands = commands.map(|line| line.split(' ').next().unwrap()).filter(|word| !word.is_empty());
        let options = COMMANDS.into_iter().flat_map(|help| help.split("--").skip(1));
        let options: Vec<&str> = options
            .map(|rest| rest.split(|c| !is_name(c)).next().unwrap())
            .filter(|name| !name.is_empty())
            .collect();
        assert!(options.contains(&"from-file") && options.contains(&"password-file"), "{options:?}");
        let commands: Vec<&str> = commands.collect();
        assert!(commands.contains(&"video-tools") && commands.len() > 25, "{commands:?}");
        for (shell, script, dashes) in shells {
            let has = |word: &str| {
                script.match_indices(word).any(|(at, _)| {
                    !script[..at].ends_with(is_name) && !script[at + word.len()..].starts_with(is_name)
                })
            };
            for command in commands.iter().copied().chain(Key::all().map(Key::name)) {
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
