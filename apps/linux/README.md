# Linux app

GTK 4 and libadwaita 1.8, in Rust. A thin client of the engine, like every UI here: see
[architecture](../../docs/architecture.md), [local API](../../docs/protocol.md) and the
[design guide](../../docs/design.md) for all apps. Closing the window ends the process, and the engine keeps
downloading.

| Path in `src` | Role |
|---|---|
| `engine.rs` | Talks to the engine on threads of its own; `window/messages.rs` receives what it tells |
| `model.rs` | The downloads as a list that GTK can show |
| `window/` | Layout, list, selection, actions, removing with undo |
| `details/`, `statistics/` | The two pages next to the list, or in its place where there is little room |
| `chart/` | One widget for all charts. What it shows is a `Figure`: plain data that is tested without a display |
| `add/`, `files/` | Adding links and torrents, and the tree of files with check boxes |
| `video/` | What a page offers, the choice of a quality, and the programs that fetch videos |
| `page_links.rs` | Everything that a web page leads to |
| `checklist.rs` | A long list with check boxes and a search, for videos, languages and links |
| `adding.rs` | Hands several downloads over, and asks about those that are in the list already |
| `preferences/` | A page for each group of settings, and the search through all of them |
| `advice.rs` | What helps against which error |
| `memory.rs` | Window size and hints, in `app.ini` next to the state of the engine |

Some things are easy to break:

- **Drawing.** The app uses the cairo renderer, which needs about half the memory, but paints the whole window
  whenever something in it changes. Whatever moves by itself therefore waits for `Window::draw_progress`,
  which runs twice a second at most. Views ask the engine only while somebody can see them (`ticker.rs`).
- **Waiting.** What takes as long as others need, such as looking at a page or moving a file to another drive, goes
  through `Engine::search`. It has a connection of its own, which is closed as soon as the future is dropped, so keep
  the handle and abort it when a dialog closes.
- **What a link is** decides the engine (`links.read`). `links.rs` only looks for text that may be one.
- **A setting** needs a row on its page and nothing else: `PreferencesDialog::on_load` shows it, `change` sends it.
  The search finds it by its title and subtitle.
- **Room.** Everything has to fit 360 units with text at 150 %. libadwaita complains if it does not, and every
  complaint in the log of the app fails its test.
- **No help from the desktop.** A tiling desktop has no window buttons and maybe no portal. Each dialog has a button
  that closes it.
- **Removing.** A removed download disappears at once, but the engine hears of it only when the time to undo is
  over or the app exits (`window/removal.rs`). Lists and sums have to use `Window::visible_infos`.

## Tests

```sh
cargo test -p ldm-gtk        # logic
make test-linux-ui           # the app itself
```

The second one needs sway, grim, xkbcli, at-spi2-core and python-gobject, and for some tests `wl-copy`, yt-dlp and
FFmpeg. It starts a compositor without a
screen, and in it the app with the real engine and `ldm-testserver`, all in temporary folders. The tests use a
virtual mouse and keyboard and see the app as a screen reader does. `apps/linux/tests/ui/run.py NAME` runs one
of them.

## Made-up downloads

```sh
cargo build -p ldm-demo
apps/linux/tests/ui/run.py --screenshots /tmp/pictures      # every view, light and dark, narrow and wide
```

`ldm-demo` is an engine that pretends, with torrents, mirrors and errors in all variations. To look around in
it yourself:

```sh
export LDM_STATE_DIR=/tmp/ldm-demo
target/debug/ldm-demo everyday &                            # or extreme, many, failed, empty
target/debug/ldm-gtk
```
