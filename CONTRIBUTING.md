# Contributing

Reports, ideas and code are welcome.

- **Something does not work:** open an [issue](https://github.com/habibium/libre-download-manager/issues/new/choose).
  For a security problem, see [SECURITY.md](SECURITY.md) instead.
- **A small fix:** open a pull request.
- **Something larger:** open an issue first, so that nobody works for nothing. A new feature usually needs a place in
  the engine, the protocol and five apps.

People with a real Windows computer, an ARM one above all, help a lot by just trying the app.

## Find your way

| Folder | |
|---|---|
| `crates/ldm-engine` | Downloads files. `ldm-torrent`, `ldm-media` and `ldm-archive` do torrents, videos and archives |
| `crates/ldmd` | The background program around it, which all apps for computers talk to |
| `crates/ldm-cli` | The `ldm` command and its full screen |
| `apps` | The apps: `linux`, `windows`, `apple` and `android` |
| `extension` | The browser extension |

[docs/architecture.md](docs/architecture.md) explains how they work together, [docs/protocol.md](docs/protocol.md) how they
talk, and [docs/design.md](docs/design.md) how the apps look. The README tells how to
[build](README.md#development) each of them.

## Before a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --locked -- --deny warnings
make test-rust
```

Then the tests of what you have changed: `make test-extension`, `make test-linux-ui`, `make test-install`, or those that the
README of an app names. Test with `LDM_STATE_DIR` set to an empty folder, and the extension in a browser profile of
its own, so that your own downloads and logins stay out of it.

- Add a test for what you fix or add. `ldm-testserver` plays servers of all kinds, also bad ones.
- Names of files, links and everything else from servers, pages and torrents are untrusted.
- Never write cookies, passwords or full addresses to a log.
- Comments say what the code cannot: why, or what breaks otherwise.
- After a change in `Cargo.lock`, run `node scripts/licenses.mjs`. It needs
  [cargo-about](https://github.com/EmbarkStudios/cargo-about).

## Commits

The changelog is made of them, so write for the people who use the program:

```
feat(linux): sort the list by size
fix(engine): continue after the server has changed the address
```

`feat`, `fix` and `perf` appear in the changelog; `refactor`, `test`, `docs`, `build`, `ci` and `chore` do not. The scope is the
part: `engine`, `torrent`, `media`, `cli`, `extension`, `linux`, `windows`, `apple`, `android` and so on.

## License

This program is free software under the [GPL 3.0 or later](LICENSE), with a
[permission for the Windows App SDK](LICENSE-EXCEPTION). By contributing, you agree that your work is under the same
terms. You keep the copyright, and there is nothing to sign. Only bring code and pictures of others whose license
allows that, and say where they come from.
