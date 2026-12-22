# Local API

The engine (`ldmd`) serves JSON-RPC 2.0 on a Unix socket, one JSON message per line.
Every UI, the `ldm` command and the browser host use this API and nothing else.

| | Default | Override |
|---|---|---|
| Socket | `$XDG_RUNTIME_DIR/libre-download-manager/engine.sock` | `LDM_SOCKET` |
| State | `~/.local/state/libre-download-manager` | `LDM_STATE_DIR` |
| Engine binary | `ldmd` next to the client, then in `PATH` | `LDM_DAEMON` |

On macOS, both are in `~/Library/Application Support/libre-download-manager`.

Socket and state are accessible to the current user only. The engine also checks the
user ID of every connecting process.

On Windows the socket is the named pipe `\\.\pipe\libre-download-manager-<SID of the user>`, the state is in
`%LOCALAPPDATA%\libre-download-manager`, and the engine is `ldmd.exe`. `LDM_SOCKET` takes the full path of a
pipe and has to be set together with `LDM_STATE_DIR`. Anybody can create a pipe with that name, so a client
checks that it belongs to the current user before it sends anything.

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
| `download.pause_all` `.resume_all` `.clear_finished` | | `{}` |
| `settings.get` | | `Settings` |
| `settings.update` | any subset of `Settings` | `Settings` |
| `events.subscribe` | | `{}`, then notifications |

`resume` also retries failed and restarts cancelled downloads. `cancel` deletes the partial
data but keeps the entry; `remove` drops the entry too.

Calls on one connection are answered in order. Use a second connection next to a slow `download.add`.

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

## Verified adds

With `verify: true` the engine requests the file before it answers. The call fails if the server
returns an error, sends the file compressed, cannot be saved to the folder or, with `expected_size`,
announces another length or none. The browser extension
relies on this and gives up the browser's own download only after the engine has accepted.

A verified download starts at once, even if `max_concurrent` is reached, because its link may work only
this once.

If the client disconnects before it has received the answer, the engine drops the download again.
