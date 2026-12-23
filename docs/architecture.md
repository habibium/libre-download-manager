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
| `apps/android` | Jetpack Compose app with the engine inside, see [android.md](android.md) |
| `apps/apple` | SwiftUI apps for the Mac, iPhone and iPad |
| `apps/windows` | WinUI 3 app, see its [README](../apps/windows/README.md) |
| `extension` | Browser extension, Manifest V3 |
| `crates/ldm-ffi` | The engine as a library for phones, with Kotlin and Swift bindings made by UniFFI |
| `crates/ldm-windows` | What the Windows programs need from the system; empty elsewhere |
| `crates/ldm-testserver` | HTTP server that misbehaves on request |

## Terminal

`ldm` holds the commands and, in `src/tui`, the full screen.

| Module | Role |
|---|---|
| `look`, `chart`, `report` | Text with a meaning instead of a colour, charts and descriptions. Commands and full screen use the same |
| `tui/app` | State and what keys do to it. Knows neither the terminal nor the engine, so tests drive it directly |
| `tui/view`, `form`, `files` | Drawing into the buffer of `ratatui-core`. `tui/screens` holds what tests expect to see |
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

Finished files get the quarantine mark, as from a browser, so that Gatekeeper checks programs. The link is
left out of it, because macOS would keep it in a database.

The code for `apps/apple` is divided by what it needs:

| Path | Role |
|---|---|
| `LdmKit` | Models and the logic of lists and forms, for both apps |
| `LdmKit`, product `LdmDaemon` | Client of the local API, engine start, browsers, `ldm` command |
| `LdmPhone` | The embedded engine and the hand-over to the system |
| `Shared`, `macOS`, `iOS`, `ShareExtension` | Views and system services |

The packages use neither SwiftUI, AppKit nor UIKit and are tested on Linux, too. Progress changes only the
entry it belongs to, never the list, so SwiftUI redraws a single row.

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
other credentials are not handed over: the system may send these to the target of a redirect.

The app hands over as soon as it becomes inactive, not when it is in the background: transfers that start
there are discretionary, and iOS may delay them until the phone is charging on Wi-Fi. Without a network the
engine holds all downloads; the system still gets the running ones and waits by itself. The app asks for
pieces of at least 4 MB and at most 128 per download, with `If-Match` instead of `If-Range`. If the file has
changed, a server answers `If-Range` with the whole file, once per piece, and nobody could stop that while
the app is suspended. `BGContinuedProcessingTask` is not used: the system may end it at any time, and it
needs iOS 26.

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
3. An idle worker takes over the second half of the largest remaining segment, unless its connection
   is about to finish anyway. A segment whose connection went silent is taken over completely.
4. A server that rejects extra connections gets fewer. Broken connections come back after a backoff;
   the download fails only after `max_retries` attempts in a row without progress.
5. Data goes to `<name>.part`. When everything is there, the file is synced and renamed. A name that
   is already taken gets a number.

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

In Firefox the engine gets the request headers that the browser has sent. In Chromium the cookies come
from the cookies API, as they do in both browsers for the context menu.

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
