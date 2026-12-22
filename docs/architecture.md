# Architecture

```
 GTK app ─────┐
 ldm (CLI) ───┼── JSON-RPC over a Unix socket ── ldmd ── ldm-engine ── HTTP
 browser ─────┘                                    │
   └ extension ── native messaging ── ldm-native-host
```

One engine does all the work. UIs are thin clients that show what it reports, so each platform can
have a native one. Closing a UI ends its process; the engine keeps downloading.

| Path | Role |
|---|---|
| `crates/ldm-types` | Data model and text formatting shared by everything below |
| `crates/ldm-engine` | The engine as a library. No processes, sockets or IPC in here |
| `crates/ldm-ipc` | Protocol, blocking client, starting the engine on demand |
| `crates/ldmd` | Background process: engine plus API server |
| `crates/ldm-cli`, `crates/ldm-native-host` | Command line and browser host |
| `apps/linux` | GTK 4 and libadwaita app |
| `apps/windows` | WinUI 3 app, see its [README](../apps/windows/README.md) |
| `extension` | Browser extension, Manifest V3 |
| `crates/ldm-testserver` | HTTP server that misbehaves on request |

## Planned platforms

Windows (WinUI 3) and macOS (SwiftUI) use the same process model; `ldm_ipc::transport` is the place
for a named pipe. Phones embed `ldm-engine` through UniFFI. iOS only downloads in the background
through `URLSession`, which is why the engine reaches the network only through the `Transport` trait.

## How a download runs

1. The first request asks for `bytes=0-`. The answer settles length, range support, validators
   (`ETag`, `Last-Modified`) and the file name.
2. With range support, more workers join. Each opens its own HTTP/1.1 connection; HTTP/2 is not
   offered because it would put all segments on one connection.
3. An idle worker takes over the second half of the largest remaining segment, unless its connection
   is about to finish anyway. A segment whose connection went silent is taken over completely.
4. A server that rejects extra connections gets fewer. Broken connections come back after a backoff;
   the download fails only after `max_retries` attempts in a row without progress.
5. Data goes to `<name>.part`. When everything is there, the file is synced and renamed. A name that
   is already taken gets a number.

## Surviving a crash

Every two seconds the engine syncs the partial file and then saves which ranges are on disk, in this
order, so the saved state never claims bytes that could be lost. After a restart it continues from
there. Requests carry `If-Range`; if the file has changed on the server, the download starts over
instead of mixing versions. Without `ETag` and `Last-Modified` only a changed length can be noticed.

A login page or error message sent in place of the file never replaces it: the download fails, keeps its
data and can be resumed.

## Privacy

Cookies and other headers are stored with the download, because a resume needs them, and are deleted
once it has completed. State files are `0600` in a `0700` directory. Headers never appear in logs or
error messages, and after a redirect to another origin only harmless ones are sent along.

## Resource use

Every connection has fixed buffers (64 kB for reading, 256 kB for writing). Progress events are
limited to about three per second and download. An engine without clients and work exits after two
minutes.
