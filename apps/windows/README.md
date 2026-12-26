# Windows app

WinUI 3 and C#. A thin client of the engine, like every UI here: see
[architecture](../../docs/architecture.md) and [local API](../../docs/protocol.md). Closing the window
ends the process, and the engine keeps downloading.

| Path | Role |
|---|---|
| `src/LibreDownloadManager.Core` | Protocol client, starting the engine, reconnecting, view models. No WinUI, so it is tested on Linux as well |
| `src/LibreDownloadManager` | Views in XAML |
| `tests/LibreDownloadManager.Core.Tests` | Unit tests, and tests against the real engine, `ldm-testserver` and made-up downloads of `ldm-demo` |
| `linux` | Builds the app on Linux |

## Views

[The design guide](../../docs/design.md) says what they show. How they are made:

- **`DownloadsPage`** holds the list, and `DetailsView` next to it from a width of 860. Below that, the details
  take the place of the list. `StatisticsPage` and `SettingsPage` cover both, with a way back in the title bar.
- **`Chart`** is one control for all graphs and maps. What it draws is a `Figure` of the Core: plain data that
  turns itself into shapes in the path syntax and labels, so tests check axes, positions and texts without a
  window. `App.xaml` maps the inks of a figure to colours, also for high contrast.
- **`AddDialog`** asks the engine what the links are (`links.read`) while somebody types. A video is looked up at once
  and shown by `VideoView`; if its programs are missing, `MediaToolsView` offers them in the same place, as it does in
  the settings. `AddingViewModel` is what the dialog has in common with `PageDialog`, the links on a page: adding one
  after the other, asking about what is in the list already, and keeping what was refused.
- **`ChoicesView`** is the list with check marks for videos, languages and links. Up to 10,000 of them, so a filter
  brings another collection instead of removing rows one by one.
- **`PlansViewModel`** knows why downloads wait or are slow, and counts down the last minute before the computer
  sleeps or shuts down. The banners above the list only show what it says.
- **`FieldBox`** is a text field in the settings whose value counts once the user is done with it.
- **The clipboard** is only read when the window gets the focus. What was offered once is remembered as a hash.
- **`Poll`** asks for details and statistics once a second, and only while they are in view.
- **`Removals`** hides what was removed for eight seconds before the engine hears about it. Closing the window
  makes it final.
- **`Advice`** knows by the words of an error what helps against it. The first remedy is the button in the list.
- **Shortcuts** are in one list in `MainWindow`. A text field takes some keys for itself, so the window looks at
  them first, except for those that belong to the text, such as Ctrl+V and Ctrl+Z.

## Build

Needs Windows, the .NET 10 SDK, and Visual Studio or its build tools with "Desktop development with C++",
for ARM64 also with the ARM64 libraries.

```powershell
cargo build -p ldmd -p ldm-testserver -p ldm-demo
cargo build -p ldm-torrent --example offer
apps/windows/build.ps1                        # tests, then publishes to apps/windows/artifacts/x64
apps/windows/build.ps1 -Architecture arm64 -SkipTests
```

To start it, put `ldmd.exe` next to `LibreDownloadManager.exe` or set `LDM_DAEMON` to its path.

## Test

```powershell
apps/windows/ui-test.ps1 -App apps/windows/artifacts/x64 -Programs target/debug
```

This clicks through the published app with an engine and state of its own, and saves screenshots in light and
dark, narrow and wide to `artifacts/screenshots`. After a failure the folder also holds `failure.png` and
`failure.txt`, the tree of controls. It needs a desktop, and switches the app theme of the user for the time it
runs. `-HighContrast` adds pictures in high contrast.

Most of the pictures for videos, links and plans come from there as well, because `ldm-demo` answers all methods at
once and needs neither yt-dlp nor the internet.

The pictures named `*-demo-*` show made-up downloads from `ldm-demo`, an engine that pretends, with torrents,
mirrors, errors and names of all lengths. To look around in it yourself:

```powershell
$env:LDM_STATE_DIR = "$env:TEMP\ldm-demo"; $env:LDM_SOCKET = '\\.\pipe\ldm-demo'
Start-Process target/debug/ldm-demo.exe everyday      # or extreme, many, failed, empty
apps/windows/artifacts/x64/LibreDownloadManager.exe
```

The tests of the Core run on Linux too:

```sh
cargo build -p ldmd -p ldm-testserver -p ldm-demo && cargo build -p ldm-torrent --example offer
cd apps/windows && dotnet test --project tests/LibreDownloadManager.Core.Tests
```

`XamlTests` read the views themselves: whether every resource exists, also in WinUI, and whether everything has a
name for screen readers. The XAML compiler checks neither.

### Build it on Linux

```sh
apps/windows/linux/build.sh                 # compiles all code against the real SDK, as a check
apps/windows/linux/build.sh publish x64     # the same as build.ps1, in artifacts/x64
```

[docs/windows-installer.md](../../docs/windows-installer.md#on-linux) lists what this needs. Two tools of the
Windows App SDK run under Wine, in changed copies:

- **The XAML compiler** relies on a part of the .NET Framework that Wine lacks, and on `==` for types, which means
  something else in Mono. `patch-xaml-compiler.cs` corrects both.
- **The resource indexer** `makepri.exe` asks `shcore.dll` for a function that Wine only has elsewhere. `shpath.def`
  describes a small library that passes it on.

`lld-link` replaces the linker of Visual C++. An app built this way was compared with the one that GitHub had built
on Windows. All files but the program are the same, byte for byte. In the program, the manifest, icons, exports and
the managed code are the same. What differs:

- One generated lookup of types has its entries in another order.
- The version of the C runtime, which is the one that `cargo xwin` fetches.
- `lld-link` folds a few more functions that are equal, places thread-local variables elsewhere and keeps two
  sections of their own for them, and writes no data for profiling tools.
- On ARM64, a program for x64 would run with slower memory access, because `lld-link` cannot mark accesses that need
  no order. There is an app for ARM64.

The app does not start under Wine, which lacks a function that WinUI needs (`NtCreateWaitCompletionPacket`).

## Packaging

| | Unpacked | Compressed (xz) |
|---|---|---|
| `LibreDownloadManager.exe`, Native AOT | 11 MB | 3 MB |
| Published folder, with the WinUI runtime | 67 MB | 19 MB |
| The same without Native AOT, but with .NET | 219 MB | |
| Installer of the shared Windows App Runtime 2.7.2 | | 125 MB |

- **Native AOT.** No .NET on the computer, a small program, a fast start. `x:Bind` instead of `Binding`, and
  casts to WinUI types carry `[DynamicWindowsRuntimeCast]`; the build fails where one is missing, because
  such a cast would fail silently after trimming.
- **The WinUI runtime next to the app** instead of the shared Windows App Runtime. Few computers have version
  2, and its installer is seven times as large as this whole app. Microsoft supports both
  [ways](https://learn.microsoft.com/windows/apps/package-and-deploy/self-contained-deploy/deploy-self-contained-apps).
  The price: updates of the runtime need a new version of this app, and it does not share memory with other
  WinUI apps. For the shared runtime, set `WindowsAppSDKSelfContained` to `false` and refer to
  `Microsoft.WindowsAppSDK.Runtime`.
- **Only `Microsoft.WindowsAppSDK.WinUI`.** The full package adds the machine learning and widget runtimes.
- **Unpackaged and per user.** No certificate is needed to install it, and the engine, the `ldm` command and
  the browser host work like on the other systems.

### For the installer

- Needs Windows 10 2004 (build 19041) or newer. No prerequisites, neither .NET nor Visual C++.
- Copy the published folder as a whole, then add `ldmd.exe`, `ldm.exe`, `ldm-native-host.exe` and `extension\`.
- Close `LibreDownloadManager.exe` before replacing it, and stop the engine with `ldm stop`.
- `LibreDownloadManager.exe LINK...` opens the app with the dialog to add these links, which can be web links,
  magnet links or full paths of `.torrent` files. A second start hands them to the window that is already open.
- Windows asks once whether `ldmd.exe` may accept connections, as soon as a torrent runs. Torrents also work
  without that, but fewer people can reach them.

## Icon

`Assets` holds the icon of the Linux app without its margin. After a change, render
`apps/linux/data/icons/hicolor/scalable/apps/*.svg` with the view box `8 8 112 112`: `AppIcon.png` with 64
pixels, `AppIcon.ico` with 16, 20, 24, 32, 40, 48, 64 and 256.
