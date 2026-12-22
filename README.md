# Libre Download Manager

A download manager for Linux. It fetches files over several connections at once, pauses and resumes
them, survives restarts, and takes over downloads from your browser.

- `ldm-gtk`, the app
- `ldm`, the same for the terminal
- a browser extension that hands downloads over
- `ldmd`, a small background engine that does the work. The others start it when they need it, and it
  exits after two minutes with nothing to do. Closing the app does not stop your downloads.

## Requirements

- Linux with GTK 4 and libadwaita 1.8 or newer
- Rust 1.96 or newer to build it
- for browser capture: Chromium, Chrome, Brave, Vivaldi, Edge or Firefox. A browser from Flatpak or
  Snap usually cannot start programs outside its sandbox, so capture does not work there.

On Arch Linux: `sudo pacman -S --needed base-devel rust gtk4 libadwaita`

## Install

```sh
make install
```

This builds everything and installs it to `~/.local`, without root. Use `make install PREFIX=/usr/local`
for another place. Run it again to upgrade; running downloads continue with the new version.

If `ldm` is not found afterwards, add `~/.local/bin` to your `PATH`.

## Mac

Needs macOS 14 or newer, on Apple silicon or Intel.

1. Open the `.dmg` and drag the app to **Applications**.
2. Open it from there. If macOS refuses because it cannot check the developer, allow it under **System
   Settings › Privacy & Security**.
3. To take over downloads from the browser, open **Settings › Browsers** and follow the three steps. The
   app registers itself with Chrome, Chromium, Edge, Brave, Vivaldi, Arc and Firefox, and corrects that
   when it was moved.
4. For the `ldm` command, choose **Settings › Command Line › Install**. This creates a link in
   `/usr/local/bin`, or in `~/.local/bin` if the first one belongs to the administrator.

Closing the app does not stop downloads. **Quit and Stop Downloads** in the app menu does.

To uninstall, switch off **Take over downloads from browsers**, remove the command, choose **Quit and Stop
Downloads** and move the app to the trash. The list and the settings are in
`~/Library/Application Support/libre-download-manager`.

## iPhone and iPad

Needs iOS or iPadOS 17. Add links in the app, from the share sheet of other apps, or with the **Download
Link** action in Shortcuts. Files appear in the Files app, in the folder of this app.

When you leave the app, iOS itself continues the downloads. Not possible for files that a server only sends
in one go, and for links with a password: these run while the app is open, and the list says so. If you
swipe the app away, everything waits until you open it again.

There is no ready-made package: iOS only installs apps that are signed with an Apple developer account. See
[Development](#development).

## Capture downloads from the browser

Install the app first, then load the extension.

### Chromium, Chrome, Brave, Vivaldi, Edge

1. Open `chrome://extensions`.
2. Switch on **Developer mode**.
3. Click **Load unpacked** and choose `~/.local/share/libre-download-manager/extension`. The folder is
   hidden; in the file dialog, press Ctrl+L and type the path.
4. Click the extension's icon. It should say "Connected".

After an upgrade, click the reload arrow of the extension on the same page.

### Firefox

Not tested yet. Firefox loads unsigned extensions only until it is closed.

1. Open `about:debugging#/runtime/this-firefox`.
2. Click **Load Temporary Add-on** and choose `manifest.json` in
   `~/.local/share/libre-download-manager/extension`.

### If it says that the app is not installed for this browser

The installer registers with the browsers it finds. If you installed the browser later, run
`make install` again or:

```sh
~/.local/share/libre-download-manager/register-browsers.sh register ~/.local/bin/ldm-native-host
```

### What happens to a download

When a download starts, the extension passes its address, name, cookies and referring page to the
engine. The engine asks the server for the file. Only when the server agrees does the extension cancel
the browser's own copy. If anything goes wrong, the browser downloads the file as usual, including its
"Save as" dialog.

The browser always keeps downloads from private windows, results of submitted forms, files that a
page generates, and downloads started by other extensions.

Click the icon to switch capturing off, or to skip files under 1 MB. **Download link with Libre
Download Manager** in the context menu of links, images, audio and video works even when capturing is
off.

### Why an extension?

Browsers offer no setting for an external download manager, and the alternatives are worse:

- Remote debugging would do, but Chrome
  [no longer allows it](https://developer.chrome.com/blog/remote-debugging-port) for the normal
  profile.
- A proxy would have to break open every encrypted connection.
- Watching the download folder reveals neither the cookies a download needs nor a way to stop the
  browser's copy.

### Permissions of the extension

| Permission | Used to |
|---|---|
| `downloads` | notice downloads and cancel the browser's copy |
| `cookies` | fetch files that need you to be logged in |
| `webRequest` | tell form submissions from links. It only observes and changes nothing |
| Access to all websites | read those cookies and requests, whichever site a download comes from |
| `nativeMessaging` | talk to the app |
| `contextMenus` | add the context menu entries |
| `notifications` | tell you when a download from the context menu fails |
| `storage` | remember the two switches |

Cookies go to the engine on your computer and from there only to the site they belong to.

## Command line

```sh
ldm add https://example.com/file.iso                 # start and return
ldm add https://example.com/file.iso -f              # start and show progress
ldm add URL1 URL2 --dir ~/Videos --limit 2M          # several files, limited to 2 MB/s each
ldm add URL -o name.zip --cookie @cookies.txt        # secrets from a file, not visible in 'ps'

ldm list
ldm follow                                           # progress of everything that is running
ldm pause 3
ldm resume all
ldm remove 3 --delete-file

ldm settings                                         # show all
ldm settings connections 16
ldm settings download-dir ~/Downloads
```

`ldm --help` and `ldm add --help` list everything.

## Files

| | |
|---|---|
| Finished downloads | your download folder, or the `download-dir` setting. Unfinished ones end in `.part` |
| Settings, list, log | `~/.local/state/libre-download-manager` |
| Programs | `~/.local/bin/ldm`, `ldmd`, `ldm-gtk`, `ldm-native-host` |
| Extension | `~/.local/share/libre-download-manager/extension` |
| Browser registration | `NativeMessagingHosts/io.github.habibium.libre_download_manager.json` in the browser's profile directory |

## Uninstall

```sh
make uninstall
```

Downloaded files, settings and the list stay; delete `~/.local/state/libre-download-manager` to get rid
of the latter two. Remove the extension on the browser's extension page.

## Development

```sh
cargo build                 # programs in target/debug
make test-rust              # unit and integration tests
make test-extension         # needs Node.js 22 and Chromium; uses a throwaway profile
make test-install           # installs into a temporary directory
```

To try a build without touching your own downloads, set `LDM_STATE_DIR` to an empty directory.

The Mac and iPhone apps are in `apps/apple`. On a Mac with Xcode 26 or newer, [Rust](https://rustup.rs) and
[XcodeGen](https://github.com/yonaskolb/XcodeGen):

```sh
apps/apple/scripts/build.sh        # .dmg in apps/apple/build/dist; signing: see the top of the script
apps/apple/scripts/test.sh         # packages, Mac app, iPhone and iPad simulators
open apps/apple/LibreDownloadManager.xcodeproj
```

Their logic is in two Swift packages that also build and run their tests on Linux.

[docs/architecture.md](docs/architecture.md) explains how the parts fit together,
[docs/protocol.md](docs/protocol.md) the local API.

## License

[GPL-3.0-or-later](LICENSE)
