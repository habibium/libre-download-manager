# Windows installer

An [Inno Setup](https://jrsoftware.org/isinfo.php) installer for the current user, without administrator
rights. It installs to `%LOCALAPPDATA%\Programs\Libre Download Manager`.

## Build it

Needs Rust, Node.js 22 and Inno Setup 6.7 or newer. For ARM64 also `clang`, for example from LLVM.

```powershell
cargo build --release --locked -p ldm-cli -p ldmd -p ldm-native-host
apps/windows/build.ps1
node scripts/windows/package.mjs            # target/installer/LibreDownloadManager-<version>-x64-setup.exe
```

For ARM64 add `--target aarch64-pc-windows-msvc` to the first command, `-Architecture arm64 -SkipTests` to
the second and `--arch arm64` to the third. `node scripts/windows/package.mjs --help` lists the options.

The programs contain the C runtime (`.cargo/config.toml`), so they need nothing that Windows lacks. The
variable `RUSTFLAGS` replaces that setting: leave it unset, or add `-C target-feature=+crt-static` to it.

### On Linux

```sh
make dist-windows                           # both installers, in target/dist
scripts/windows/dist.sh arm64               # only one, in target/installer
```

This builds the same installers without Windows. It needs, besides Rust and Node.js 22:

| | For |
|---|---|
| Rust targets `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc`, and [cargo-xwin](https://github.com/rust-cross/cargo-xwin) | Engine, `ldm` and browser host |
| LLVM with `clang`, `lld-link`, `llvm-lib` | Compiling C code and linking |
| `cargo xwin cache xwin` | Fetches the libraries of Visual C++ and the Windows SDK to `XWIN_CACHE_DIR`, for the app as well |
| .NET 10 SDK | The app. `DOTNET` names another command than `dotnet` |
| [Wine](https://www.winehq.org) with its Mono, tested with 11.23 | The XAML compiler, the resource indexer and Inno Setup. `WINE` names the one for the app |
| Inno Setup, installed in the Wine prefix | The installer. `ISCC` holds its path, such as `C:\Program Files (x86)\Inno Setup 6\ISCC.exe` |

`apps/windows/linux/build.sh` builds the app; its [README](../apps/windows/README.md#build-it-on-linux) says how
the result differs from a build on Windows. Paths of this computer are left out of the programs.

## Staging folder

`package.mjs` fills this folder and gives it to `packaging/windows/setup.iss`:

```
target/installer/<arch>/
  app/                          installed as it is
    LibreDownloadManager.exe    with all files of its published folder
    ldmd.exe
    ldm.exe
    ldm-native-host.exe
    extension/
    licenses/                   ours, and those of the libraries
  prerequisites/                optional
```

`--stage-only` stops after filling it and `--use-stage` starts from it, for example to sign the programs in
between. `--sign <command>` signs the installer and its uninstaller.

### Prerequisites

There are none today: the app brings the Windows App SDK along. If that changes, put the installers into a
folder and pass it with `--prerequisites`. Setup runs each `.exe` in there, in alphabetical order, before
it copies anything.

- `<name>.exe.args` holds its command line. Without it, that is `--quiet`, as for
  `WindowsAppRuntimeInstall-x64.exe`.
- It has to do nothing if its part is already installed, and to work without administrator rights.
- An exit code other than 0 and 3010 stops Setup with a message, and nothing is installed.

## What it does

| | Install or upgrade | Uninstall |
|---|---|---|
| App | Windows asks it to close | is asked to close |
| Engine | `ldm stop`. If one was running, the new one starts and continues its downloads | `ldm stop` |
| Browsers | `ldm-native-host --register` | `ldm-native-host --unregister`, which leaves the entries of others |
| `PATH` of the user | adds the folder, can be deselected | removes it |
| Start menu | adds the app | removes it |
| Start at login | keeps the choice of the user | removes it |
| Magnet links, `.torrent` files | open with the app, can be deselected. Not selected if another program has them | removes the entries of the app only |
| Settings, list | kept | asks, and keeps them when silent |
| Downloaded files | kept | kept |

`/VERYSILENT /SUPPRESSMSGBOXES /NORESTART` runs both without a window; `/LOG=<file>` explains problems.
`/MERGETASKS=torrentsinstead` takes torrents over from another program, `/MERGETASKS=!torrents` leaves them alone.

A program that the user has chosen in the settings of Windows stays in charge. No installer can change that,
but the app is then listed there under "Default apps".

The installer is not signed, so SmartScreen warns about it until enough people have used it.

## Test it

```powershell
cargo build --release --locked -p ldm-testserver
node scripts/windows/test-install.mjs target/installer/LibreDownloadManager-0.1.0-x64-setup.exe target/release
```

This installs for the current user, so it refuses to run where the app is already in use. It takes over a
download as a browser would, kills the engine and replaces it while it downloads, compares checksums, and
checks that uninstalling leaves only the user's data. `package.mjs --without-app` builds an installer
without the app for this. On Linux it runs in the Wine prefix of `$WINEPREFIX`, whose `Downloads` folder is
usually a link to the real one.
