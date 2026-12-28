# Architecture

```
 GTK app ─────┐
 ldm (CLI) ───┼── JSON-RPC over a Unix socket ── ldmd ── ldm-engine ── HTTP, FTP
 browser ─────┘                                    │
   └ extension ── native messaging ── ldm-native-host
```

One engine does all the work. UIs are thin clients that show what it reports, so each platform can
have a native one. Closing a UI ends its process; the engine keeps downloading.

| Path | Role |
|---|---|
| `crates/ldm-types` | Data model and text formatting shared by everything below |
| `crates/ldm-engine` | The engine as a library. No processes, sockets or IPC in here |
| `crates/ldm-torrent` | BitTorrent client that the engine uses for torrents, see [torrents.md](torrents.md) |
| `crates/ldm-archive` | Unpacks archives from strangers. Knows nothing of the engine |
| `crates/ldm-media` | Runs yt-dlp for videos and fetches the programs for that, see [videos.md](videos.md) |
| `crates/ldm-ipc` | Protocol, blocking client, starting the engine on demand |
| `crates/ldmd` | Background process: engine plus API server |
| `crates/ldm-cli`, `crates/ldm-native-host` | Command line and browser host |
| `apps/linux` | GTK 4 and libadwaita app, see its [README](../apps/linux/README.md) |
| `apps/android` | Jetpack Compose app with the engine inside, see [android.md](android.md) |
| `apps/apple` | SwiftUI apps for the Mac, iPhone and iPad |
| `apps/windows` | WinUI 3 app, see its [README](../apps/windows/README.md) |
| `extension` | Browser extension, Manifest V3 |
| `crates/ldm-ffi` | The engine as a library for phones, with Kotlin and Swift bindings made by UniFFI |
| `crates/ldm-windows` | What the Windows programs need from the system; empty elsewhere |
| `crates/ldm-testserver` | HTTP and FTP servers that misbehave on request, also as a set of mirrors, and proxies |
| `crates/ldm-demo` | Engine that only pretends, with torrents, mirrors and errors for trying views |

## Terminal

`ldm` holds the commands and, in `src/tui`, the full screen.

| Module | Role |
|---|---|
| `look`, `chart`, `report` | Text with a meaning instead of a colour, charts and descriptions. Commands and full screen use the same |
| `settings` | Every setting as words that can be entered again. `ldm settings` and the page of the full screen share it |
| `add`, `video`, `links`, `plans`, `advice` | What the commands do, and the parts of it that the full screen needs as well |
| `secret` | Asks for passwords, and hides them in addresses |
| `tui/app` | State and what keys do to it. Knows neither the terminal nor the engine, so tests drive it directly |
| `tui/form`, `tui/video` | The form. It asks the engine what the links are after every change, and shows the last answer until then |
| `tui/view`, `menu`, `options`, `page`, `picks`, `ask`, `files` | Drawing into the buffer of `ratatui-core`. `tui/screens` holds what tests expect to see |
| `tui/engine` | Connections to the engine, on threads of their own |
| `tui/session`, `events`, `keys`, `screen` | The terminal: modes, signals, input and output |

- **Names come from strangers.** `output::clean` drops control characters and invisible ones; everything drawn
  goes through it. Terminals disagree about the width of many characters, so after each foreign one the cursor
  is set again, and text with combining marks gets the most columns that any terminal may use for it.
- **The terminal is given back** in every case, also after a panic, a signal, or Ctrl+Z. If the terminal itself
  is gone or takes nothing any more, the program ends.
- **Nothing is drawn without a reason.** The main thread sleeps until something arrives. Progress is drawn at
  most four times a second, and only cells that have changed are sent.
- On Unix, keys are read by `tui/keys` instead of `crossterm`, which loses keys that arrive together with a new
  window size and never ends when the terminal is gone.

## Mac

The Mac app works like the Linux one. Its bundle holds all programs in `Contents/MacOS` and the browser
extension in `Contents/Resources`. What an installer does elsewhere, the app does itself:

- At every start it registers `ldm-native-host` with the browsers, corrects entries that point to an old
  place, and does the same for the link that makes `ldm` a command. Not from a disk image, or from the
  random folder in which macOS runs a fresh download until it is moved.
- An engine of another version, still running from before an update, is replaced. It saves its progress and
  the new one continues.
- Only apps may show notifications. When a download ends, `ldmd` starts the app with the message in
  `LDM_NOTIFICATION`; it shows the notification without opening a window and exits.

- It looks at the clipboard only when its window gets the focus. Where the system would ask the user before that, it
  only learns that there is a link, and the button "Paste" reads it.
- With its item in the menu bar, which is off at first, it goes on without a window.

Finished files get the quarantine mark, as from a browser, so that Gatekeeper checks programs. The link is
left out of it, because macOS would keep it in a database.

The code for `apps/apple` is divided by what it needs:

| Path | Role |
|---|---|
| `LdmKit` | Models and the logic of lists and forms, for both apps |
| `LdmKit`, product `LdmDaemon` | Client of the local API, engine start, browsers, `ldm` command |
| `LdmPhone` | The embedded engine and the hand-over to the system |
| `Shared`, `macOS`, `iOS`, `ShareExtension` | Views and system services |
| `Pictures` | Programs that draw the real views with made-up downloads, for `scripts/pictures.sh` |

The packages use neither SwiftUI, AppKit nor UIKit and are tested on Linux, too: also axes, maps and texts of
charts, the tree of files, and which step helps against which error. Progress changes only the entry it belongs
to, never the list, so SwiftUI redraws a single row. Progress, statistics and details change on the same beat,
twice a second at most.

The Mac shows details or statistics in an inspector beside the list, the iPad in the second column of a split
view, which the iPhone turns into pages. Both draw them with the same views in `Shared`, where a `DownloadHost`
does what differs between the systems. `Engine.abilities` says what a system allows, and views leave out the
rest: phones fetch no videos and hear nothing from a browser. The apps register for `magnet:` and `.torrent`
with the lowest rank, so that they never replace another program without being asked.

`scripts/pictures.sh` shows how all of this looks without taking over the screen: windows of the Mac app that are never
opened are drawn into files, and simulators run without the Simulator app. On the Mac, switches and bars are grey, because
the system draws them as in the background. `phone.yml`, the part of the project for iPhone and iPad, is left
out until its engine library is built, so that a build of the Mac app does not need that.

## Phones

Phones run the engine inside the app, through `ldm-ffi`. Android lets it work in the background, as
[android.md](android.md) describes.

Phones also lose their network, or have one that costs money. With `hold`, all transfers stop and their
downloads go back to the queue with their progress; `release` lets them go on. Without it they would use up
their retries within minutes and fail.

iOS suspends apps, and only its own background `URLSession` goes on. When the app leaves the screen,
`hand_over` stops the running downloads and lists the byte ranges they lack. The system fetches these
as files, `take_back` checks each one against the known version of the file and copies it into place,
and `end_hand_over` lets the engine continue with whatever is missing. Until then the downloads keep
their place among the simultaneous ones. Downloads without range support and those with cookies or
other credentials are not handed over: the system may send these to the target of a redirect. Neither are
those over FTP or through a proxy from the settings of the engine, which the system does not know.

The app hands over as soon as it becomes inactive, not when it is in the background: transfers that start
there are discretionary, and iOS may delay them until the phone is charging on Wi-Fi. Without a network the
engine holds all downloads; the system still gets the running ones and waits by itself. The app asks for
pieces of at least 4 MB and at most 128 per download, with `If-Match` instead of `If-Range`. If the file has
changed, a server answers `If-Range` with the whole file, once per piece, and nobody could stop that while
the app is suspended. `BGContinuedProcessingTask` is not used: the system may end it at any time, and it
needs iOS 26.

Plans count only while the app is open: nothing of ours can wake it at a certain time, and what the system fetches
follows neither the hours for downloads nor the slow mode. The app says so where they are set.

## Windows

The same processes, with a named pipe in place of the socket. `ldm_ipc::transport` holds the client side,
`ldmd` has a module per system for the listener, detaching and the end of the session.

- **Access.** The pipe and the state folder have a protected access list with the current user as the only
  entry, and the pipe rejects other computers. Whoever connects sees the user as the owner of the pipe; a
  client refuses to talk to any other. The engine creates the first instance of the pipe, or none.
- **Turning clients away.** An engine that is about to exit empties the access list of the pipe. New
  clients then start another engine, and one that got in at the last moment is still served.
- **Detaching.** `ldmd` and `ldm-native-host` are GUI programs without a window, so no console ever appears.
  The engine inherits no handles, leaves the job of its caller, and closes when the user logs off: a hidden
  window hears about that.
- **Partial files are sparse.** NTFS otherwise fills everything before a write with zeros, and the last
  segment comes early. The mark is removed at the end, because Windows does not mount sparse disk images.
- **Finished files** are moved to their name with write-through and without replacing anything. Before that
  they get the mark of the web (`Zone.Identifier`, zone 3), with the addresses of the file and the page
  but without passwords, query and fragment. SmartScreen and Office rely on it.
- **Names.** Reserved devices, trailing dots and `:` are avoided on all systems. On Windows, files that the
  Explorer acts on when it merely shows their folder, such as `.lnk` and `.url`, get `.download` appended.
- **Notifications** are toasts under the application ID `io.github.habibium.LibreDownloadManager`, which the
  engine registers for the user. The shortcut in the start menu has the same ID. A click opens the folder.

[windows-installer.md](windows-installer.md) describes the installer.

## How a download runs

1. The first request asks for `bytes=0-`. The answer settles length, range support, validators
   (`ETag`, `Last-Modified`) and the file name.
2. With range support, more workers join. Each opens its own HTTP/1.1 connection; HTTP/2 is not
   offered because it would put all segments on one connection.
3. An idle worker takes over a part of the segment that would take longest, so that both end at the same
   time. It gets all of it if the other connection went silent, or is much slower with little left.
4. A server that rejects extra connections gets fewer. Broken connections come back after a backoff;
   the download fails only after `max_retries` attempts in a row without progress.
5. Data goes to `<name>.part`. When everything is there, it is compared with the checksum if there is one.
   Then the file is synced and renamed. A name that is already taken gets a number.

## Connections

Some servers limit every connection, others the client as a whole, and only a measurement can tell. A
download starts with four connections and doubles them as long as that makes it faster, up to
`Settings::connections`. If it does not, the new ones are closed, and the next attempt follows 30 seconds
later, then after twice that time. (`sources/growth.rs`)

- **Slow connections.** One with less than a quarter of the speed of its siblings is replaced. If the host
  has several addresses, connections start out spread over them, and new ones go to those that have been fast.
- **Silent connections** lose their part after two seconds if others went on receiving data, and after five
  if all of them fell silent together.
- **Redirects.** The parts go straight to where the first answer came from. That saves a detour for each of
  them, and keeps them on one server where the original address leads to another mirror every time. When the
  target refuses, as signed links do after a while, the original address is asked again.
- **Names** are looked up once a minute, not once per connection. An older answer serves while the name
  server is silent.
- **Several versions.** If one address of a host has another version of the file, it is avoided. Only when an
  address that had the right one changes its mind, the file has really changed.
- **A drive that hangs** only holds up its own downloads. Commands take turns for each download, not for all of
  them (`Inner::turn`), and give up waiting after `Timing::ending`.

## Protocols and proxies

Everything goes through `Transport`, which takes an address with some headers and returns a status, headers and
a body. `net.rs` opens the connections below it: names, proxies and TLS are the same for all protocols.

**FTP** (`ftp.rs`) answers in the terms of HTTP, so that parts, retries, limits and resuming work as they are.
`REST` becomes a range, `SIZE` the length and `MDTM` the validator. "550" becomes 404 or 403, a refused login 401,
and whatever is over in a moment 503, always with a text of its own (`MESSAGE`). A folder becomes a web page with
its files.

- Every part needs a session of its own. One that is free is used again, also after its file was cut off in the
  middle. So a server that allows a single session still gets one part after the other. A refusal of a login that
  has worked before counts as "too many connections", and the download goes on with fewer.
- Files come from the same address as the answers, whatever `PASV` says.
- `ftps` begins in the clear at port 21 and turns to TLS before the login, or begins with TLS at port 990. If the
  address names no port, the second one is tried when the first does not work. Without encryption, also of the
  files, the download fails. Their connections continue the TLS session of the commands, as many servers demand.
- A path is relative to the folder of the login, as in RFC 1738. If nothing is there, it is taken from the top
  folder. Names that are not UTF-8 stay as they are; for old servers, a name is tried in Latin-1 as well.

**Proxies** (`net/proxy.rs`). `Settings::proxy` counts for new connections at once.

| Mode | |
|---|---|
| `system` | `http_proxy`, `https_proxy`, `ftp_proxy`, `all_proxy` and `no_proxy` of the environment in which the engine was started, in small or capital letters. If none is set, the settings of Windows or of the network on a Mac. Scripts (PAC) are ignored. Desktops on Linux keep their proxy elsewhere, so there it has to be entered |
| `manual` | `http://`, `https://`, `socks5://` (names are looked up here) or `socks5h://` (names are looked up by the proxy). Without a scheme, `http` |
| `none` | |

- This computer is always reached directly. `bypass` holds what else is: names, with those below them, `*` for
  anything, addresses, networks such as `10.0.0.0/8`, each with a port if wanted. `<local>`, which is there at
  first, stands for the network around: names without a dot, those that end in `.local`, `.lan`, `.internal` or
  `.home.arpa`, and private addresses. Take it out for a proxy that leads into a private network, such as `ssh -D`.
- An address that makes no sense is an error, and never a reason to go around the proxy.
- A proxy for HTTP gets requests for `http` as a whole and is asked for a connection (`CONNECT`) for everything
  else. If it refuses that for FTP, it is asked to fetch the file itself.
- It hears the password only after it has asked, and in the way that it has asked for.
- **Strangers stay outside.** With `Route::public_only`, the engine looks up the name itself, and the proxy gets the
  address that was judged instead of the name. With `socks5h` nobody may look up the name here, so these sources
  are left out: announced mirrors, proxies for GitHub, and redirects of trackers. Checksums of GitHub still
  come, as no stranger chooses the address of its API.

**Logins** (`logins.rs`) are in `logins.json`, not in the settings, and only leave the engine towards their server.

- They are for exactly one host and port, and only for the address that a download was added with: neither for
  mirrors nor after a redirect to another host, even if there is a login for that one. Otherwise any site could
  have the user's name sent around.
- HTTP servers get them after a 401, as Digest (SHA-256, then MD5) if they offer it, else as Basic. How a server
  has asked is remembered, so that the parts of a file do not cost a question each.
- Once they went over an encrypted connection, they never go over another one.
- A login in the address of a download wins. If that is only a name, the saved password for this name counts.
- With the end of a download, the password in its address is deleted like its cookies and headers, and only the name stays.
  Whoever wants the file again needs a saved login, or types the password once more.

## Addresses

`links.rs` knows which addresses the engine takes, when two of them are the same, and what they lead to. The list
of sites with videos is in `links/kind.rs`, with the shape of their addresses. `links/page.rs` reads a web page as
a sequence of tags, without building a tree, so it gets along with pages that are not well-formed.

**Known.** Two addresses are the same without regard to `http` or `https`, the fragment, the usual port, needless
escapes and parameters of advertisers (`utm_…`).

**A new link for the same file** has to lead to the same length. If its server confirms the version (`ETag`,
`Last-Modified`), that suffices. Otherwise the first 64 kB and three random stretches of what is there have to be
the same. Then the download goes on with it, without waiting in the queue, because such links may expire soon.

**Which failures a new link cures**: 400, 401, 403, 404, 410, 419, 498, and a web page in place of the file, if
the address has worked before or carries a signature.

**Moving a file.** Within a drive it gets another name. To another drive it is copied, as `.part` until it is
complete there, and only then deleted here. The state knows the target before anything moves, so after a crash
it is clear where the file is. While a download runs, a new name waits for the end, and for another folder it is
interrupted for a moment. If it cannot be resumed, it moves when it is complete.

## Checksums

A checksum comes from the user, from the server (`Repr-Digest`, `Digest`, Metalink) or, for release files of
GitHub, from its REST API. The strongest one counts; a strong one from the user settles it. The state is
`Checking` meanwhile, and `downloaded` tells how far a large file is. The hash is computed on a blocking thread
with a buffer of 256 kB. After a pause or a crash it starts again from the partial file.

If the file does not match, its data is deleted and the download fails; a retry starts from zero. If mirrors
have sent parts of it, only those are fetched again first, from the origin alone, and only once. The mirrors
in question are not asked again for this download.

## Several sources for one file

The origin starts at once. A `Scout` looks for mirrors next to it and tests them (`mirrors.rs`); nothing waits
for that, and a mirror that fails never counts as a failure of the download. `Sources` decides which source gets
the next connection (`sources.rs`): each has a chance to show its speed, then connections go where they bring
most. A mirror is given up for a minute, then for longer, if it has less than a tenth of the speed of the best
one, or three faults within a minute. The origin always remains. If it stops answering, the mirrors finish the
download, also after a restart.

| Mirrors | Come from | Are used if |
|---|---|---|
| Of the user | `AddRequest::mirrors` | five random parts are the same as those from the origin, or a strong checksum is known |
| Announced | `Link: rel=duplicate`, Metalink | the origin has published a strong checksum over HTTPS |
| Proxies | `Settings::github_proxies` | the file belongs to a public release, and the API tells its SHA-256 |

**Trust.** Whoever sends a part could change it. So strangers, which is everybody the user has not named, only
take part if a SHA-256 or SHA-512 reveals that, and if this checksum came over HTTPS in every step from the
address of the user to the server that sent it. MD5 and SHA-1 are compared as well, but never open that door.
A checksum from the user does not open it either: it proves the file, not that the origin wants it to come
from elsewhere.

- `Referer` follows the rule of browsers: the whole page for its own server, `https://host/` for others, nothing from
  HTTPS to HTTP, nothing for FTP, and never a name, password or fragment. The rule holds again after every redirect.
  Whoever takes over a download (iOS) follows redirects unseen, so it gets the host at most.
- Mirrors get no cookies, credentials, `Referer` or other headers of the download, and see the user agent of
  the engine instead of that of the browser.
- A download with cookies, credentials or unusual headers only uses mirrors of the user, because the file may
  not be for everybody. Release files of GitHub are the exception: the API is asked without a login, so a
  checksum from there means that the file is public. Private repositories have none for strangers.
- The browser extension hands over the permanent address of a release file instead of the signed one, to which
  GitHub redirects and which works for an hour only.
- Strangers must use HTTPS and cannot lead the engine to this computer or its network, neither by address nor
  by name or redirect, unless the origin is there itself. That holds behind a proxy as well, see
  [above](#protocols-and-proxies). The check sits where the connection is made
  (`Route::public_only`, and `public_redirects` for whoever may be inside but must not
  choose where else to go).
- GitHub hears one question per release and hour, without anything about the user. If it refuses, because it
  allows 60 an hour, the download goes on without a checksum and without proxies.
- `use_mirrors = false` leaves only the mirrors of the user, and no questions to GitHub.

**Metalink** documents are found through `Link: rel=describedby`, as MirrorBrain sends it. MirrorCache, which
openSUSE uses, only says `Vary: Accept` in its redirect, so the engine asks again for that type.

The state remembers which stretches of the file are from which mirror. That is what allows to repair a damaged
file without fetching all of it, and to compare mirrors with bytes that are certainly from the origin.

## Plans

`engine/planning.rs` holds what depends on the clock. `follow_plans` brings everything in line with it: the status,
the limit, the reasons for waiting, and which downloads have to go back into the queue. `start_queued` calls it first,
so it runs after every change of the list and the settings. In between, one task watches the clock, but only while
something depends on it.

- **Timers are not trusted.** They stand still while a computer sleeps and know nothing of clocks that are set. The
  task sleeps until the next event at the longest, but never more than 20 seconds, and then looks at the clock on
  the wall.
- **Hours are intervals**, not times on the clock. `clock.rs` turns the window of each day into a beginning and an end
  in Unix time. That is why nothing is interrupted when an hour comes twice in autumn.
- **Tests set the clock.** `EngineConfig::clock` is one that they bring along, with its own time zone.

## Unpacking

A download is completed before its archive is unpacked, and the saved state says so. Only clients see it as being
processed. So nothing that happens here can cost the file, and it takes no place among the simultaneous downloads.
One archive is unpacked at a time.

It goes into a hidden folder next to the archive, whose name the state knows before it exists. When all of it is
there, the folder gets its name, without replacing anything. If something goes wrong, or after a crash, it is deleted.
After two attempts that took the engine down, there is no third one.

Whoever made an archive is a stranger, so `ldm-archive` keeps to these rules:

| | |
|---|---|
| Names | A `..` in one makes the whole archive unacceptable. Absolute ones begin in the folder. What Windows cannot have or acts upon is renamed there |
| Links | They are made at the very end, so nothing is written through one. Those that lead out of the folder are left out, and those that go up after another name, because that could be a link itself |
| Hard links | Only to files from the same archive |
| Devices, pipes | Left out |
| Whatever follows the end of an archive | Not unpacked, and counted as left out, so the archive is not deleted |
| The same name twice | The second one gets a number |
| Size | At most 200 times the archive or 10 GB, whichever is more, and never more than there is space. What an archive says about itself is checked before the first file, and counted all the same |
| Number of files | At most a million, and 10,000 plus one for every 20 bytes of the archive |
| Memory | 512 MB for the dictionary of a decoder, 128 MB on phones |
| Parts of a ZIP archive that overlap | Refused, as that is how a small one becomes endless |
| Encrypted archives | Refused before anything is written |

Files that come out of it carry the mark of a download like the archive itself. Only whether a file can be executed is
taken from its permissions.

The decoders are written in Rust: `flate2` with `miniz_oxide`, `bzip2`, `lzma-rust2`, `ruzstd`, `deflate64` and, for 7z,
`sevenz-rust2`. The readers for ZIP and tar are our own, because the rules above have to hold in them. A test damages
archives in random ways; `LDM_FUZZ_SECONDS=600 cargo test -p ldm-archive damaged` goes on for longer.

All of this makes `ldmd` 520 kB larger in the release profile on Linux, from 3.84 to 4.36 MB.

There is no RAR, see [protocol.md](protocol.md#unpacking).

## Around downloads

`ldmd` does what concerns the whole computer (`system.rs`), so none of it exists on phones. It uses programs that
belong to the system instead of libraries of our own for D-Bus and the like.

| | Linux | Mac | Windows |
|---|---|---|---|
| Stay awake | `gnome-session-inhibit` or `kde-inhibit`, elsewhere `systemd-inhibit` | `caffeinate` | `SetThreadExecutionState` |
| Start at login | entry in `~/.config/autostart` | agent in `~/Library/LaunchAgents` | value in the `Run` key of the user |
| Sleep, shut down | `systemctl`, which asks logind | `pmset`, System Events | `SetSuspendState`, `ExitWindowsEx` |

- **Awake** means that something is loaded, sent, checked or unpacked. What waits for its time does not keep the
  computer awake. The screen may go dark and lock. Whatever keeps the computer awake ends with the engine, even if
  that is killed.
- GNOME and KDE only keep the automatic sleep away. With logind alone, as under Hyprland, `systemctl suspend` is
  refused as well while something runs. Closing a laptop still works.
- **At login** the engine starts and leaves again after two minutes if nothing is left to do. The entry is corrected
  at every start of the engine. A program that runs from a build folder, a temporary one or a disk image never writes
  one. Desktops that switch the entry off themselves are left alone.
- **Nobody is overruled.** Other programs can keep the computer from sleeping or shutting down, and programs with
  unsaved work can object, as when the user does it. There is no administrator involved. macOS asks once whether the
  engine may control System Events; that question appears when the user chooses to shut down later.

## Torrents

The engine treats a torrent as a download with another way to get its data. `engine/torrents.rs` does for it what
`transfer.rs` does for a file: names, queue, patience, seeding. A `TorrentClient` does the rest and gets what it
needs: a place on disk that is reserved, the limits, the transport, and somebody who saves its state. The engine
crate does not know which client that is. [torrents.md](torrents.md) has the details.

- **Limits.** `TorrentTraffic` counts every block and holds it to the limit of the download, to its share by
  priority, or to the common one. A torrent that nobody sends anything to claims no share.
- **Priorities.** While something more important is loading, a torrent asks at most two users for data.
- **Nothing runs without a torrent.** Port, DHT and all connections belong to an object that the running torrents
  share. The last one takes it along.

## Videos

Pages with a video are downloads with a third way to get their data. `engine/media.rs` settles the folder, the name,
attempts and limits; a `MediaClient` runs yt-dlp and FFmpeg, which the engine crate knows nothing about.
[videos.md](videos.md) has the details.

- **Limits.** The programs get the lower one of the limit of the download and its share of the common one when they start,
  and are started again when that changes for good (`engine/media/pace.rs`).
- **No process outlives the engine**, however it ends, and nothing private is in the arguments of one.

## How a browser download is taken over

The browser gives up its own copy only after the engine has accepted the job, see
[verified adds](protocol.md#verified-adds). Until then the browser waits, and when anything fails it goes on.

- **Chromium** asks the extension through `downloads.onDeterminingFilename`, before any "Save as"
  dialog. By then it is clear that this is a download.
- **Firefox** has no such event. Its `downloads.onCreated` comes too late: a download cancelled then
  stays in the downloads panel, and its placeholder has taken the file name. So the extension holds the
  response back with a blocking `webRequest` listener, but only where the headers leave no doubt that
  Firefox would save it. If the page is left meanwhile, Firefox drops the held response; when the engine
  refuses it as well, the extension starts the download again in Firefox.

A `.torrent` file goes the same way, and the engine then loads what it stands for. **Magnet links** never become
a download in the browser, which asks the system for a program instead:

- In **Chromium**, a script watches for clicks on them, but only while **Take over magnet links** is on. It is
  off at first, so nothing is taken from another program. Only real clicks count. If the engine refuses, the link goes on to the system.
- In **Firefox**, the extension offers itself with `protocol_handlers`. Firefox keeps the program of the system if
  there is one, and the user can choose the extension in its settings. Any page may open such a link without a
  click, so a page of the extension asks before it adds anything.

In Firefox the engine gets the request headers that the browser has sent. In Chromium the cookies come
from the cookies API, as they do in both browsers for the context menu.

## How the extension finds a video

| Path | Role |
|---|---|
| `video-watch.js` | In every page while the button is wanted. Looks under the pointer at most eight times a second, and only if there is a video or a shadow root |
| `video-source.js` | Which address and title belong to a video: the page, or the post it is in |
| `video-overlay.js` | The button and the panel in the page: place, focus, events |
| `video-panel.js` | The choices, the same in the page and in the popup |
| `videos.js` | In the background. The only one that talks to the app and reads cookies |
| `streams.js` | Playlists that the tabs have loaded, in memory |

- **The button moves nothing.** It is an element with a closed shadow root in the top layer, and only there while it can be
  seen. In full screen and under a modal dialog it has to be inside of that element, because browsers ignore clicks on
  everything else. A video that is in full screen by itself cannot hold anything.
- **A page can neither press nor watch it.** Only trusted events count. The scripts are first in line for those of the mouse
  and keyboard and keep them from the page, whose player would otherwise pause at the space bar. If the page changes the
  element, for example to hide it below something else, it is put right again, and clicks do not count for a moment.
- **Nothing moves under the pointer** when the qualities arrive: they are added below what is there.
- **The background believes little.** A panel can only ask about the site of its own frame, as the browser reports it. For a
  link from the context menu it gets a key instead of an address. It learns titles, sizes and progress, never cookies.
- **Order.** The page's address, then up to three streams of the tab, then the file that the page plays. Of the playlists of
  a tab, those that follow another one within five seconds or are in its folder are its parts.

The native host answers one request and ends. Each request names what it does; there is none for settings, logins, folders or
other programs. Looking at a page may take 75 seconds and ends when the browser closes the connection; everything that a
download of the browser waits for has 10.

## Surviving a crash

**When a download is to blame.** An answer that nobody has thought of could end the engine, and end it again at every
start. So each start is counted and saved before anything happens (`trial.rs`), and forgotten when the download has
ended in any way, has run for 30 seconds or has saved another megabyte; a page with a video gets three minutes. Whatever
still has a count at the next start is a suspect. Suspects start one after the other, so that it turns out who it is, and after three starts
without an end the download is paused and says why. A regular end, or a loss of power later on, never counts.

Every two seconds the engine syncs the partial file and then saves which ranges are on disk, in this
order, so the saved state never claims bytes that could be lost. After a restart it continues from
there. Requests carry `If-Range`; if the file has changed on the server, the download starts over
instead of mixing versions. Without `ETag` and `Last-Modified` only a changed length can be noticed.

A login page or error message sent in place of the file never replaces it: the download fails, keeps its
data and can be resumed.

## Privacy

Cookies and other headers are stored with the download, because a resume needs them, and are deleted
once it has completed. The address of the page, without its login, stays. State files are `0600` in a `0700` directory. Headers never appear in logs or
error messages, and after a redirect to another origin only harmless ones are sent along. What mirrors, proxies
and GitHub learn is described under [several sources](#several-sources-for-one-file).

## Resource use

Every connection has fixed buffers (64 kB for reading, 256 kB for writing). Progress events are
limited to about three per second and download. An engine without clients and work exits after two
minutes. While something is planned, it looks at the clock three times a minute.
