# Windows app

WinUI 3 and C#. A thin client of the engine, like every UI here: see
[architecture](../../docs/architecture.md) and [local API](../../docs/protocol.md). Closing the window
ends the process, and the engine keeps downloading.

| Path | Role |
|---|---|
| `src/LibreDownloadManager.Core` | Protocol client, starting the engine, reconnecting, view models. No WinUI, so it is tested on Linux as well |
| `src/LibreDownloadManager` | Views in XAML |
| `tests/LibreDownloadManager.Core.Tests` | Unit tests, and tests against the real engine and `ldm-testserver` |
| `linux` | Compiles the app on Linux, as a check |

## Build

Needs Windows, the .NET 10 SDK, and Visual Studio or its build tools with "Desktop development with C++",
for ARM64 also with the ARM64 libraries.

```powershell
cargo build -p ldmd -p ldm-testserver
apps/windows/build.ps1                        # tests, then publishes to apps/windows/artifacts/x64
apps/windows/build.ps1 -Architecture arm64 -SkipTests
```

To start it, put `ldmd.exe` next to `LibreDownloadManager.exe` or set `LDM_DAEMON` to its path.

## Test

```powershell
apps/windows/ui-test.ps1 -App apps/windows/artifacts/x64 -Programs target/debug
```

This clicks through the published app with an engine and state of its own, and saves screenshots in light and
dark to `artifacts/screenshots`. After a failure the folder also holds `failure.png` and `failure.txt`, the
tree of controls. It needs a desktop, and switches the app theme of the user for the time it runs.

The tests of the Core run on Linux too:

```sh
cargo build -p ldmd -p ldm-testserver
cd apps/windows && dotnet test --project tests/LibreDownloadManager.Core.Tests
```

### Compile it on Linux

```sh
apps/windows/linux/build.sh
```

This runs the XAML compiler of the Windows App SDK under Wine and checks all code against the real SDK,
including the analyzers for Native AOT. The XAML compiler relies on a part of the .NET Framework that Wine
lacks, so the script changes a copy of it to use the one in .NET. The result lacks its resource index and
does not start; Wine also misses a function that WinUI needs (`NtCreateWaitCompletionPacket`).

## Packaging

| | Unpacked | Compressed (xz) |
|---|---|---|
| `LibreDownloadManager.exe`, Native AOT | 7 MB | 2.5 MB |
| Published folder, with the WinUI runtime | 63 MB | 17 MB |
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
- `LibreDownloadManager.exe LINK...` opens the app with the dialog to add these links. A second start hands
  them to the window that is already open.

## Icon

`Assets` holds the icon of the Linux app without its margin. After a change, render
`apps/linux/data/icons/hicolor/scalable/apps/*.svg` with the view box `8 8 112 112`: `AppIcon.png` with 64
pixels, `AppIcon.ico` with 16, 20, 24, 32, 40, 48, 64 and 256.
