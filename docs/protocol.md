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
does this. The engine exits by itself after two minutes without clients or unfinished work.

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
| `torrent.inspect` | `{url}` or `{torrent}` | `TorrentPreview` |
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
`2` unacceptable request, `3` rejected by `verify`, `4` not possible in the current state.

## Events

After `events.subscribe` the engine sends a `snapshot` notification with all downloads and the
settings, then `event` notifications:

```json
{"jsonrpc":"2.0","method":"event","params":{"type":"updated","data":{"id":3,"state":"downloading"}}}
```

Types are `added`, `updated`, `removed` (data is the id) and `settings`. State changes are sent at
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
this once.

If the client disconnects before it has received the answer, the engine drops the download again, unless it is
a torrent that was in the list before.
