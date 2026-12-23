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
| `advice.rs` | What helps against which error |
| `memory.rs` | Window size and hints, in `app.ini` next to the state of the engine |

Two things are easy to break:

- **Drawing.** The app uses the cairo renderer, which needs about half the memory, but paints the whole window
  whenever something in it changes. Whatever moves by itself therefore waits for `Window::draw_progress`,
  which runs twice a second at most. Views ask the engine only while somebody can see them (`ticker.rs`).
- **Removing.** A removed download disappears at once, but the engine hears of it only when the time to undo is
  over or the app exits (`window/removal.rs`). Lists and sums have to use `Window::visible_infos`.

## Tests

```sh
cargo test -p ldm-gtk        # logic
make test-linux-ui           # the app itself
```

The second one needs sway, grim, xkbcli, at-spi2-core and python-gobject. It starts a compositor without a
screen, and in it the app with the real engine and `ldm-testserver`, all in temporary folders. The tests use a
virtual mouse and keyboard and see the app as a screen reader does. `apps/linux/tests/ui/run.py NAME` runs one
of them.

## Made-up downloads

```sh
cargo build -p ldm-gtk --example demo_engine
apps/linux/tests/ui/run.py --screenshots /tmp/pictures      # every view, light and dark, narrow and wide
```

`demo_engine` is an engine that pretends, with torrents, mirrors and errors in all variations. To look around in
it yourself:

```sh
export LDM_STATE_DIR=/tmp/ldm-demo
target/debug/examples/demo_engine everyday &                # or extreme, many, failed, empty
target/debug/ldm-gtk
```
