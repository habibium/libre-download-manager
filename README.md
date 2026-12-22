# Libre Download Manager

A download manager for Linux, Windows, Mac, iPhone, iPad and Android. It fetches files over several
connections at once, pauses and resumes them, survives restarts, and takes over downloads from your
browser. On a computer it consists of:

- the app, `ldm-gtk` on Linux
- `ldm`, the same for the terminal
- a browser extension that hands downloads over
- `ldmd`, a small background engine that does the work. The others start it when they need it, and it
  exits after two minutes with nothing to do. Closing the app does not stop your downloads.

On phones and tablets it is a single app.

## Linux

Needs GTK 4, libadwaita 1.8 or newer, and Rust 1.96 or newer to build it. Taking over downloads works with
Chromium, Chrome, Brave, Vivaldi, Edge and Firefox. A browser from Flatpak or Snap usually cannot start
programs outside its sandbox, so it does not work there.

On Arch Linux: `sudo pacman -S --needed base-devel rust gtk4 libadwaita`

```sh
make install
```

This builds everything and installs it to `~/.local`, without root. Use `make install PREFIX=/usr/local`
for another place. Run it again to upgrade; running downloads continue with the new version.

If `ldm` is not found afterwards, add `~/.local/bin` to your `PATH`.

## Windows

Windows 10 version 2004 or newer, on x64 or ARM64. There is no download yet:
[docs/windows-installer.md](docs/windows-installer.md) explains how to build the installer. It needs no
administrator rights, and running a newer one upgrades; running downloads continue with the new version.

**Browsers.** The installer registers with Chrome, Chromium, Edge, Brave, Vivaldi and Firefox, also with those
that you install later. Load the extension as described below. Its folder is
`%LOCALAPPDATA%\Programs\Libre Download Manager\extension`; paste that into the file dialog.
If the extension says that the app is not installed for this browser, run
`ldm-native-host --register` in a new terminal. With your own signature for Firefox, change the ID in
`crates/ldm-native-host/src/windows/register.rs` too.

**Command line.** `ldm` works in every terminal that you open after installing. PowerShell needs quotes around
a file with secrets: `ldm add URL --cookie '@cookies.txt'`.

| | |
|---|---|
| Finished downloads | your Downloads folder, wherever you have moved it, or the `download-dir` setting |
| Settings, list, log | `%LOCALAPPDATA%\libre-download-manager`, readable for your user only |
| Programs, extension | `%LOCALAPPDATA%\Programs\Libre Download Manager` |
| Browser registration | `HKEY_CURRENT_USER\Software\<browser>\NativeMessagingHosts` |

Like a browser, the engine marks finished files as coming from the internet, so Windows may ask before it opens
a program.

**Uninstall** it in the Windows settings. Downloaded files stay, and it asks about the settings and the list.
Remove the extension on the browser's extension page.

**Development:**

```powershell
cargo test --workspace --exclude ldm-gtk
```

To try a build without touching your own downloads, set `LDM_STATE_DIR` to an empty folder and `LDM_SOCKET` to
a pipe of its own, such as `\\.\pipe\ldm-test`.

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

## Android

The app needs Android 11 or newer. To build it, install Rust, a JDK from 17 to 27 and the Android SDK, then:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
sdkmanager "platforms;android-37.2" "build-tools;36.0.0" "ndk;30.0.16248370"
cd apps/android
./gradlew assembleRelease
adb install app/build/outputs/apk/release/app-arm64-v8a-release.apk
```

Without a signing key of your own, the APK is signed with the debug key of your computer, which is enough to
install it yourself. [docs/android.md](docs/android.md) explains signing, testing and how the app works.

To add a download, paste its link into the app or share the link from another app. In Firefox for Android,
switch on **Manage downloads with another app** in the download settings, and Firefox offers the app for each
download. Files that need a login do not work this way, because Firefox passes on the link only.

Downloads go on when you leave the app and end up in the `Download` folder, or in a folder of your choice
within `Download` or `Documents`.

## Capture downloads from the browser

Install the app first, then load the extension. The paths below are those on Linux; the sections on Windows
and the Mac say where the folder is there.

### Chromium, Chrome, Brave, Vivaldi, Edge

1. Open `chrome://extensions`.
2. Switch on **Developer mode**.
3. Click **Load unpacked** and choose `~/.local/share/libre-download-manager/extension`. The folder is
   hidden; in the file dialog, press Ctrl+L and type the path.
4. Click the extension's icon. It should say "Connected".

After an upgrade, click the reload arrow of the extension on the same page. The **Errors** button
there lists two entries that only Firefox understands; they are harmless.

### Firefox

Needs Firefox 140 or newer. The normal edition of Firefox keeps only extensions signed by Mozilla,
and this one is not signed yet. So for now there are these ways:

**Until Firefox is closed**, in every edition:

1. Open `about:debugging#/runtime/this-firefox`.
2. Click **Load Temporary Add-on** and choose `manifest.json` in
   `~/.local/share/libre-download-manager/extension`.

**For good, in Firefox ESR, Developer Edition or Nightly:**

1. Run `make xpi`. It creates `target/libre-download-manager-0.1.0.xpi` and needs `zip`.
2. Open `about:config` and set `xpinstall.signatures.required` to `false`. Firefox then accepts
   unsigned extensions in general, so be careful what you install.
3. Open `about:addons`, click the gear, then **Install Add-on From File**, and choose the `.xpi`.

**For good, in every edition, with your own signature.** Mozilla signs extensions for anyone with an
account on [addons.mozilla.org](https://addons.mozilla.org/developers/) without listing them there. Its
validator finds no errors in this one, but nobody has submitted it yet.

1. An ID belongs to one account. Choose your own in `extension/manifest.json` (`gecko`, `id`), put the
   same one into `scripts/register-browsers.sh` (`firefox_extension`), and run `make install` and
   `make xpi`.
2. Submit the `.xpi` as a new add-on and choose to distribute it on your own. Signing can take a day.
3. Open the signed file in Firefox. A later version needs a higher `version` in the manifest and a new
   signature.

Afterwards, click the puzzle piece in the toolbar and then the extension. It should say "Connected".

While installing, Firefox may say that the extension collects browsing activity and website content.
That is how Mozilla calls handing addresses and cookies to a program outside the browser, here the app.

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

Firefox decides later than other browsers what becomes a download. There the extension only takes
over what Firefox is certain to save, and it leaves these to Firefox as well:

- files that Firefox can show, such as PDFs, pictures and videos, unless the server marks them as a
  download
- files for which neither the server nor the address gives a complete name
- downloads that an embedded page starts without a click, or over an unencrypted connection
- unencrypted downloads from an encrypted page, which Firefox blocks
- whatever you save yourself with **Save Link As** and the like

The browser's malware check of finished downloads does not cover the files that the app fetches.

Click the icon to switch capturing off, or to skip files under 1 MB. **Download link with Libre
Download Manager** in the context menu of links, images, audio and video works even when capturing is
off.

A "!" on the icon means that the browser withholds access to websites from the extension, so it sees no
downloads. Click the icon to allow it.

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
| `webRequest` | tell form submissions from links and, in Firefox, repeat a request with the same cookies |
| `webRequestBlocking` | hold a download back until the app has answered. Only Firefox grants it |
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

## Files on Linux

| | |
|---|---|
| Finished downloads | your download folder, or the `download-dir` setting. Unfinished ones end in `.part` |
| Settings, list, log | `~/.local/state/libre-download-manager` |
| Programs | `~/.local/bin/ldm`, `ldmd`, `ldm-gtk`, `ldm-native-host` |
| Extension | `~/.local/share/libre-download-manager/extension` |
| Browser registration | `NativeMessagingHosts/io.github.habibium.libre_download_manager.json` in the browser's profile directory; for Firefox, the same file in `~/.mozilla/native-messaging-hosts` |

## Uninstall on Linux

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
make test-extension-firefox FIREFOX=/path/to/firefox   # also needs openssl and zip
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
[docs/protocol.md](docs/protocol.md) the local API. The Windows app has a
[README](apps/windows/README.md) of its own.

## License

[GPL-3.0-or-later](LICENSE)
