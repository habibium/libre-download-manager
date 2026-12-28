# Local API

The engine (`ldmd`) serves JSON-RPC 2.0 on a Unix socket or, on Windows, a named pipe, one JSON
message per line. Every UI, the `ldm` command and the browser host use this API and nothing else.

| | Default | Override |
|---|---|---|
| Socket | `$XDG_RUNTIME_DIR/libre-download-manager/engine.sock` | `LDM_SOCKET` |
| State | `~/.local/state/libre-download-manager` | `LDM_STATE_DIR` |
| Engine binary | `ldmd` next to the client, then in `PATH` | `LDM_DAEMON` |

On macOS, both are in `~/Library/Application Support/libre-download-manager`. On Windows:

| | Default | Override |
|---|---|---|
| Pipe | `\\.\pipe\libre-download-manager-<SID of the user>` | `LDM_SOCKET`, the full path of a pipe |
| State | `%LOCALAPPDATA%\libre-download-manager` | `LDM_STATE_DIR` |
| Engine binary | `ldmd.exe` next to the client, then in `PATH` | `LDM_DAEMON` |

Socket and state are accessible to the current user only. The engine also checks the
user ID of every connecting process.

## Clients on Windows

- **Check the owner of the pipe before sending anything.** Any user can create a pipe with this name
  first, and requests carry cookies. `GetSecurityInfo` with `OWNER_SECURITY_INFORMATION` on the opened
  handle has to return the SID of the current user. The engine always sets it, even when elevated.
- Open the pipe with `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`, so that the other end cannot act
  on behalf of the user.
- `ERROR_PIPE_BUSY` means that others are connecting too: call `WaitNamedPipe` and try again.
  `ERROR_ACCESS_DENIED` means the same while an engine shuts down: its name goes away in a moment.
- If `LDM_STATE_DIR` is set, `LDM_SOCKET` has to be set as well. Clients and engine refuse to run
  otherwise, because an isolated state must not end up with the regular engine.
- Start `ldmd.exe --detach --notify` without a console and without inherited handles. The engine would
  keep the other end of a redirected output waiting. Add `CREATE_BREAKAWAY_FROM_JOB`, and leave it out if
  that is denied: Firefox ends the job of a native host with everything in it.
- With `--detach` the engine writes its messages to `engine.log` in the state folder.

## Starting the engine

A client that finds no engine starts `ldmd --detach` and retries. `ldm_ipc::Client::connect_or_start`
does this. The engine exits by itself after two minutes without clients or unfinished work. Downloads that are
planned for later count as unfinished.

## Methods

The types are defined in `crates/ldm-types`, the method list in `crates/ldm-ipc/src/protocol.rs`.

| Method | Parameters | Result |
|---|---|---|
| `engine.info` | | `{version, protocol, pid}` |
| `engine.shutdown` | | `{}` |
| `download.add` | `AddRequest`, only `url` is required | `DownloadInfo` |
| `download.list` | | `[DownloadInfo]`, oldest first |
| `download.get` `.pause` `.resume` `.cancel` | `{id}` | `DownloadInfo` |
| `download.remove` | `{id, delete_file?}` | `{}` |
| `download.set_speed_limit` | `{id, speed_limit}` | `DownloadInfo` |
| `download.set_priority` | `{id, priority}`: `low`, `normal` or `high` | `DownloadInfo` |
| `download.details` | `{id}` | `DownloadDetails` |
| `download.select_files` | `{id, files}`, for torrents | `DownloadInfo` |
| `download.move` | `{id, to}`: `first`, `earlier`, `later` or `last` | `DownloadInfo` |
| `download.start_at` | `{id, start_at}`, Unix seconds or `null` | `DownloadInfo` |
| `download.relocate` | `{id, filename?, directory?}` | `DownloadInfo` |
| `download.renew` | `{id, url, headers?, cookies?, referrer?, user_agent?}` | `DownloadInfo` |
| `download.await_link` | `{id, awaits}` | `DownloadInfo` |
| `download.unpack` | `{id}` | `DownloadInfo` |
| `torrent.inspect` | `{url}` or `{torrent}` | `TorrentPreview` |
| `media.inspect` | `{url, cookies?}` | `MediaPreview` |
| `media.tools` `.install_tools` `.remove_tools` | | `MediaTools` |
| `links.read` | `{text}` | `[Link]` |
| `page.links` | `{url, cookies?}` | `PageLinks` |
| `logins.list` | | `[Login]` |
| `logins.set` | `{host, username, password}` | `[Login]` |
| `logins.remove` | `{host}` | `[Login]` |
| `engine.when_done` | `{action}`: `nothing`, `sleep` or `shut_down` | `EngineStatus` |
| `stats.get` | | `Stats` |
| `download.pause_all` `.resume_all` `.clear_finished` | | `{}` |
| `settings.get` | | `Settings` |
| `settings.update` | any subset of `Settings` | `Settings` |
| `events.subscribe` | | `{}`, then notifications |

`resume` also retries failed and restarts cancelled downloads. `cancel` deletes the partial
data but keeps the entry; `remove` drops the entry too.

Calls on one connection are answered in order. Use a second connection next to a slow `download.add`.

Stopping a download waits until everything is saved, but no longer than 30 seconds. If its drive has not
responded by then, `pause` returns what is known, and the download is paused as soon as the drive answers.
`cancel` and `remove` fail, and can be tried again then. Other downloads are not affected.

Errors carry a `message` that can be shown to the user. The codes above zero are `1` unknown id,
`2` unacceptable request, `3` rejected by `verify`, `4` not possible in the current state, `5` in the list
already (`data.id` names it), `6` programs for videos are missing, `7` no video on the page, `8` the site wants a
login.

## Events

After `events.subscribe` the engine sends a `snapshot` notification with all downloads and the
settings and the status, then `event` notifications:

```json
{"jsonrpc":"2.0","method":"event","params":{"type":"updated","data":{"id":3,"state":"downloading"}}}
```

Types are `added`, `updated`, `removed` (data is the id), `settings` and `status`. State changes are sent at
once, progress at most four times a second per download. A client that reads too slowly gets a new
`snapshot`, which replaces everything it knew.

A `shutdown` notification precedes a deliberate stop, for example through `ldm stop`. Clients should
then wait for the user instead of starting the engine again. Without it, the engine has crashed.

`DownloadInfo.text` holds ready-to-show strings, so UIs do not format sizes or durations.

## Details and statistics

`download.details` holds what a view of a single download shows: a map of the file with the completeness of
256 equal stretches, the speed of the last five minutes with one sample per second, every connection with
its position, the servers and mirrors in use, and for torrents their files and peers. `stats.get` does the
same for all downloads together, with the traffic of the last 31 days by the hour, so that clients can make
days of their own time zone from it.

Neither is part of the events. A client asks about once a second while it shows them.

## Priorities

A higher priority leaves the queue first. If all places are taken, it gets that of a running download with a
lower priority, provided that this one can be resumed. While it runs, lower ones use at most two connections.
A limit for all downloads is divided 16 : 4 : 1 between `high`, `normal` and `low`; what one of them cannot
use goes to the others.

## Torrents

`download.add` takes a magnet link as `url`, or the content of a `.torrent` file in Base64 as `torrent`. An
`http` link whose answer is a `.torrent` file, by its type or name, becomes a torrent as well; it is fetched
with the cookies and headers of the request, and the file itself is not kept. The same torrent a second time
leads to the download that is there already.

`torrent.inspect` lists the files before that. For a magnet link it asks other users, for two minutes at most.
Closing the connection ends the search. Adding the torrent within half an hour fetches nothing again.

`files` and `download.select_files` name the wanted files by `TorrentFile::index`. Hybrid torrents have hidden
files, so there may be gaps between the indexes. More files of a complete torrent put it back into the queue.

| State | Of a torrent |
|---|---|
| `connecting` | asks who has the files, or what a magnet link stands for; `total` may be missing until then |
| `checking` | compares what is on disk; `downloaded` counts that |
| `retrying` | nobody has sent anything for three minutes; `error` says why, as far as it is known |
| `seeding` | complete, and still sent to others; ends by itself, see [torrents.md](torrents.md#sending) |

`connections` are the users with a connection, `sources` those who send something. `uploaded` counts over the
whole life. The addresses of trackers in `download.details` are cut after the host, because those of private
communities hold a key.

## Videos

With `media` in it, `download.add` takes `url` for a page and fetches the video or sound there, through
[yt-dlp](https://github.com/yt-dlp/yt-dlp). What `media` leaves out comes from `Settings::media`. The `kind` is
`media`; the state is `connecting` while the page is read and `processing` while picture and sound are joined.
`download.details` tells the title, site and quality in `media`, and has no map, connections or sources.

`media.inspect` tells before that what is there: title, picture, heights, sizes, subtitles. For a playlist or a
channel it lists the `entries`. Each of them is added on its own; `folder` keeps them together.

`cookies` are those of the browser for the page. The engine tries without them first, because sites may block
accounts that download a lot, and uses them only if the site refuses.

Without the programs, both methods fail with `6`. `media.tools` says what is missing and how large it is; ask the
user before `media.install_tools`. Ask `media.tools` once a second for the progress of that. A phone brings the
programs along, or has `is_supported` false. `is_ready` means that videos work at all. If `download_size` is not `0`,
something that makes them better is missing or old, such as FFmpeg, so offer it then as well. `media.remove_tools`
also ends an installation, and fails with `3` while a video is being fetched with these programs.

A `height` of `0` is a video whose site does not tell its size; call that "Best" only. A live stream has no `total`, and
pausing it ends the recording with a finished file: `download.pause` then answers with `completed`.
[videos.md](videos.md) tells how all of this works, and what is not possible.

## Links

`links.read` finds the links in a text, as somebody pastes it, and tells by their addresses what they are: a
`file`, a `torrent`, `media` for a page of a site that is known for videos, or a `page`. A pattern in square or
curly brackets makes many of one: `[001-120]`, `[a-f]`, `{jpg,png}`. `page.links` does the same for all links,
pictures and videos of a web page, and for the files of an FTP folder. Both return at most 10,000 links, each once.
Links of more than 16 kB are left out, and what comes after 4 MB of links together. A pattern that would make more
than that is refused with a text that says so: `2` for `links.read`, `3` for `page.links`.
It takes as long as the site does, 45 seconds at most; closing the connection ends it.

`url` takes `http`, `https`, `ftp` and `ftps` everywhere. A name and password in it are for that download alone, and
the password is gone from `url` once the download is `completed`. `logins.set` keeps them for a server, for HTTP and
FTP, and for a `url` with nothing but this name. `host` may be a whole address, of which the host and port
count. A wrong login fails with a text that says so, not with `8`.

`settings.proxy` holds an address with a password in it, if the proxy wants one, and is returned like that. A wrong
address is refused with `2`. [architecture.md](architecture.md#protocols-and-proxies) tells what goes through it.

`if_known: "refuse"` makes `download.add` fail with `5` if the same address is in the list, so that the client can
ask whether to load it again.

**When a link has expired.** `needs_new_link` marks a failed download whose server refuses the address. With a new
one, `download.renew` goes on where it was, if the file is the same. If the user would rather click the link on
its `page` again, `download.await_link` waits ten minutes for it: the next verified add with the same name or
length renews this download instead of making another one. That add returns the renewed download, which stays if
the client disconnects. With something else, `renew` fails with `3`, and the download is as it was. `page` is the
`referrer` of the request. The wait ends with the engine, which stays as long as somebody waits.

**Renaming and moving.** `download.relocate` works in every state, for torrents as well; only a video has to be
complete. A name that is taken gets a number, and the extension stays if it is left out, so look at the answer. It
comes when the file is there. To another drive this takes as long as copying does, so use a connection of its own:
meanwhile the state is `processing`, `downloaded` counts what is copied, and `download.pause` or `.cancel` ends it
without harm. A running download that cannot be resumed is moved when it is complete; `directory` names the new
folder at once.

`is_page` marks a finished download that turned out to be a web page, by its content, although its address or name
promised a file.

## Plans

`start_at` holds a download back until then. Setting it for a running download puts that back into the queue with
its progress, and a paused one joins the queue. `null` starts it as soon as there is a place, and
`download.resume` at once.

Outside of `Settings::download_hours` nothing starts and what runs goes back into the queue, except for what the
user resumes by hand meanwhile. That holds until the hours begin, or until the next pause. `download.resume_all`
only takes back a pause, so what it resumes waits like others. To add something and start it right now, call
`download.add` and then `download.resume`. Complete torrents are only sent to others in these hours. Checking and
unpacking come to their end at any time.

In `slow_hours`, or with `slow_now`, `slow_limit` takes the place of `speed_limit`, also if it is higher.

- A window belongs to the day on which it begins. The same time twice means 24 hours from then on.
- Everything follows the clock and the time zone of the computer as they are at that moment, also after they were
  changed and after the computer has slept. A missed `start_at` is caught up on. A sleeping computer is not woken.
- When clocks jump over the beginning of a window, it begins right after the jump. When an hour comes twice, the
  first time counts.

The status text of a queued download says what it waits for: "Starts at 02:00", "Starts on Monday at 02:00",
"Waits until 01:00". A `start_at` outside of the hours shows when it will really start.

`EngineStatus` tells what holds right now, as part of the snapshot and in `status` events.

**When everything is done.** `engine.when_done` is for once: when nothing is running, queued or planned any more,
`when_done_at` announces what happens a minute later. If that is so from the beginning, the minute begins at once.
Setting `nothing` stops it. So does everything that starts, and then it counts again after that. A client that
shows downloads should show this too, with a button to stop it.

- Torrents that are complete do not hold it up. They are sent to others again after the next start.
- If the last download is paused by hand, nothing happens, because its user is still there.
- If the computer sleeps through the end of the minute, it is forgotten.
- Only the user's own engine does it. One with another state folder (`LDM_STATE_DIR`) writes to its log what it
  would do. The same goes for `keep_awake` and `start_at_login`.

**The order of the queue.** `download.move` changes the place among queued downloads of the same priority. It fails
with `4` for all others.

## Folders and categories

`category` in `DownloadInfo` is the one from the request or, without one, the first whose `extensions` hold the end
of the file name. It follows a new name and changed categories. Torrents with several files have none.

With `Settings::sort_into_folders`, files go into the `folder` of their category unless the request names a
`directory`. Without a name in the request, the first answer of the server decides, so `directory` may change until
then. `AddRequest::folder` adds a folder below that, whichever it is; it becomes a single harmless name.

`settings.update` fails with `2` for more than 50 categories, for two with the same `id`, for folders with `..` in
them and for file types that could not be the end of a name. It writes the types in lower case without a dot.

## Unpacking

With `Settings::unpack` or `AddRequest::unpack`, a finished archive is unpacked into a new folder next to it, with
the name of the archive: ZIP, 7z, tar, also compressed with gzip, bzip2, xz or Zstandard, and single files compressed
like that. `download.unpack` does it later, also a second time. The name has to end like that of an archive, because
many other files, such as `.docx` and `.apk`, are ZIP archives inside.

The state is `processing` meanwhile, and `downloaded` counts the bytes of the archive that are done. `unpacked` names
the folder in the end. `pause` and `cancel` stop it and leave the finished download as it was.

If it does not work, the download still is `completed`. Its `error` says why, such as "Not unpacked: the archive needs
a password", and so does `text.summary`.

`delete_unpacked` deletes the archive once everything is safely on disk, unless something had to be left out. Then
`unpacked` is all that there is of the download, and `path` leads nowhere. The archive of a torrent stays, because
others still get it.

RAR is not supported. The licence of its only complete source code forbids to make a packer from it, which does not go
together with the GPL, and the free programs for it do not read all of its versions.

## After each download

`Settings::run_after` names a program and its arguments, one per entry. The engine starts it itself, without a shell,
so nothing in a file name can become a command. `{file}` in the arguments stands for the full path of the file, for
the folder of a torrent, or for the unpacked folder if the archive is gone. The program has to be a full path or the
name of one that is installed. It gets no input, its output is thrown away, and it goes on when the engine ends.

It runs once for every download that gets complete, after unpacking. If it cannot be started, only the log says so.

## Checksums and mirrors

`download.add` takes a `checksum`, such as `sha256:` and the hash in hexadecimal or Base64, and rejects what
cannot be one. The finished file is compared with it, or with one that the server publishes. The state is
`checking` meanwhile; `downloaded` then counts the bytes of a large file that are compared. `verified` tells that
the file matched. If it does not, the download fails and its data is gone.

`mirrors` holds up to 32 other addresses of the same file. `download.details` lists every source with its state and
a `note`, which says why one is not used. [architecture.md](architecture.md#several-sources-for-one-file)
explains whom the engine asks and trusts.

## Verified adds

With `verify: true` the engine requests the file before it answers. The call fails if the server
returns an error, sends the file compressed, cannot be saved to the folder or, with `expected_size`,
announces another length or none. The browser extension
relies on this and gives up the browser's own download only after the engine has accepted.

A verified download starts at once, even if `max_concurrent` is reached, because its link may work only
this once. Outside of the download hours and before its `start_at`, it waits all the same.

If the client disconnects before it has received the answer, the engine drops the download again, unless it was
in the list before: a torrent, or a download that has waited for this link.
