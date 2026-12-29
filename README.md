# Libre Download Manager

A download manager for Linux, Windows, Mac, iPhone, iPad and Android. It fetches files from web and FTP servers
over several connections at once, pauses and resumes them, survives restarts, and takes over downloads from your
browser. It also loads torrents, from magnet links and `.torrent` files. On a computer it consists of:

- the app, `ldm-gtk` on Linux
- `ldm`, the same for the terminal, with a full screen and with commands for scripts
- a browser extension that hands downloads over
- `ldmd`, a small background engine that does the work. The others start it when they need it, and it
  exits after two minutes with nothing to do. Closing the app does not stop your downloads.

On phones and tablets it is a single app.

**Download it** from the [releases](https://github.com/habibium/libre-download-manager/releases), for everything but
iPhone and iPad. [CHANGELOG.md](CHANGELOG.md) tells what is new.

## Linux

Needs GTK 4 and libadwaita 1.8 or newer, on Arch Linux `sudo pacman -S --needed gtk4 libadwaita`. Unpack the
`.tar.gz` of a release and run `./install.sh` in it. This installs to `~/.local`, without root;
`./install.sh uninstall` removes it again.

To build it yourself, you need Rust 1.96 or newer, and on Arch Linux also `base-devel`:

```sh
make install
```

Use `make install PREFIX=/usr/local` for another place. Either way, install again to upgrade; running downloads
continue with the new version.

Taking over downloads works with Chromium, Chrome, Brave, Vivaldi, Edge and Firefox. A browser from Flatpak or Snap
usually cannot start programs outside its sandbox, so it does not work there.

If `ldm` is not found afterwards, add `~/.local/bin` to your `PATH`.

Paste links with Ctrl+V, or drop them onto the window, also magnet links and torrent files. For a page with a video, the
form shows the video and asks for the quality. **Links on a Page** in the menu lists everything that a page leads to.
Click a download to see its speed, a map of its parts and the servers it comes from. A right click has everything else,
such as a new name, another folder, a later start or a new link for one that has expired. The button with the bars shows
how much you have downloaded each day. Removing can be undone with Ctrl+Z, and Ctrl+? lists all keys.

**Slow Mode** and **When Everything Is Done** are in the menu, the hours for both and for downloads in the preferences.
When you come back to the window with a link in the clipboard, it offers to download it, once; the preferences
switch that off.

## Windows

Windows 10 version 2004 or newer, on x64 or ARM64. Run the installer of a release. Windows warns about it because it
is not signed: choose **More info**, then **Run anyway**. It needs no administrator rights, and running a newer one
upgrades; running downloads continue with the new version.
[docs/windows-installer.md](docs/windows-installer.md) explains how to build it.

**Browsers.** The installer registers with Chrome, Chromium, Edge, Brave, Vivaldi and Firefox, also with those
that you install later. Load the extension as described below. Its folder is
`%LOCALAPPDATA%\Programs\Libre Download Manager\extension`; paste that into the file dialog.
If the extension says that the app is not installed for this browser, run
`ldm-native-host --register` in a new terminal. With your own signature for Firefox, change the ID in
`crates/ldm-native-host/src/windows/register.rs` too.

**Command line.** `ldm` works in every terminal that you open after installing, also as a
[full screen](#command-line). PowerShell needs quotes around
a file with secrets: `ldm add URL --cookie '@cookies.txt'`.

| | |
|---|---|
| Finished downloads | your Downloads folder, wherever you have moved it, or the `download-dir` setting |
| Settings, list, log | `%LOCALAPPDATA%\libre-download-manager`, readable for your user only |
| Programs, extension | `%LOCALAPPDATA%\Programs\Libre Download Manager` |
| Start at login | the value "Libre Download Manager" in `HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Run`, if you want that |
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

Paste links with ⌘V, or drop them onto the window, also magnet links and torrent files. Beside the list, the app
shows the speed, a map of the parts and the servers of the selected download, or statistics of all. ⌥⌘↑ and ⌥⌘↓
change the priority, ⌫ removes and ⌘Z brings it back. **Settings › Torrents › Use for Torrents** opens magnet
links and torrent files with this app; it does not take them over by itself.

Closing the app does not stop downloads. **Quit and Stop Downloads** in the app menu does.

To uninstall, switch off **Take over downloads from browsers**, remove the command, choose **Quit and Stop
Downloads** and move the app to the trash. The list and the settings are in
`~/Library/Application Support/libre-download-manager`.

## iPhone and iPad

Needs iOS or iPadOS 17. Add links, magnet links and torrent files in the app, from the share sheet of other
apps, or links with the **Download Link** action in Shortcuts. Files appear in the Files app, in the folder of
this app. Tap a download for its speed, parts and sources; the iPad shows them beside the list.

When you leave the app, iOS itself continues the downloads. Not possible for torrents, for files that a server
only sends in one go, and for links with a password: these run while the app is open, and the list says so. If you
swipe the app away, everything waits until you open it again.

There is no ready-made package: iOS only installs apps that are signed with an Apple developer account. See
[Development](#development).

## Android

The app needs Android 11 or newer. Open the APK of a release on the device; `arm64-v8a` fits nearly all.

To build it yourself, install Rust, a JDK from 17 to 27 and the Android SDK, then:

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
sdkmanager "platforms;android-37.2" "build-tools;36.0.0" "ndk;30.0.16248370"
cd apps/android
./gradlew assembleRelease
adb install app/build/outputs/apk/release/app-arm64-v8a-release.apk
```

Without a signing key of your own, the APK is signed with the debug key of your computer, which is enough to
install it yourself. [docs/android.md](docs/android.md) explains signing, testing and how the app works.

To add a download, paste its link into the app or share the link from another app. If you share a page with a video, from
YouTube for example, the app offers the video. Magnet links and torrent files open the app by themselves. In Firefox for Android, switch on **Manage downloads with another app** in the
download settings, and Firefox offers the app for each download. Files that need a login do not work this way,
because Firefox passes on the link only.

Downloads that you have planned for later start on time if you allow the app "Alarms & reminders"; it asks for that where you
choose a time. Without it, Android may let them wait until the device is charging or in use.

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
there lists entries for settings that only Firefox understands; they are harmless.

### Firefox

Needs Firefox 140 or newer. The normal edition of Firefox keeps only extensions signed by Mozilla,
and this one is not signed yet. So for now there are these ways:

**Until Firefox is closed**, in every edition:

1. Open `about:debugging#/runtime/this-firefox`.
2. Click **Load Temporary Add-on** and choose `manifest.json` in
   `~/.local/share/libre-download-manager/extension`.

**For good, in Firefox ESR, Developer Edition or Nightly:**

1. Run `make xpi`. It creates `target/libre-download-manager-<version>.xpi` and needs `zip`.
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

Click the icon to change what the app takes over:

- **Take over downloads** switches all of this off. The context menu and the button on videos go on working.
- **Smallest file to take over** leaves small files to the browser.
- **Leave Alt+clicks to the browser**: hold Alt while you click, and the browser downloads it this once.
- **Always leave to the browser** takes file types, such as `pdf, docx`, and sites, with everything below them.

The popup also shows the first downloads that are running, with buttons to pause and resume them.

**Torrents.** A `.torrent` file goes to the app like every other download, whatever its size, and the app then
loads what it stands for. Magnet links stay with the program that your system uses for them until you decide
otherwise:

- In Chromium and its relatives, click the icon and switch on **Take over magnet links**.
- In Firefox, open **Settings › General › Applications**, find `magnet` and choose Libre Download Manager. If
  your system has no other program for them, Firefox uses it right away. It asks before it adds a torrent.

### Videos and sound

Move the pointer over a video, and a small **Download** button appears in a corner of it, also in full screen and in
videos that are embedded from other sites. It offers the best quality and the sound alone at once, and every other quality
with its size as soon as the app has looked at the page. The app fetches the video with
[yt-dlp](https://github.com/yt-dlp/yt-dlp), which knows more than a thousand sites. If the programs for that are
missing, the panel asks before it gets them.

- The app looks at the address of the page or, in a list of posts, at that of the post. If there is nothing it knows, it
  takes the stream that the player has loaded, or else the file that the page plays.
- The **popup** lists the videos of the page, too. That helps where the button cannot appear: if the browser itself shows
  the video in full screen, or if you use the keyboard.
- In the **context menu**, there is **Download video** on videos, **Download video behind this link** on links, and
  **Download video on this page** everywhere else.
- Some sites only show a video to people who are logged in. Log in with this browser, and the app can fetch it as well. It
  tries without your login first, because sites may block accounts that download a lot.

Videos with copy protection, as on Netflix, cannot be fetched.

**To hide the button**, open its panel, click **⋯** and choose this site or all of them. The switches **Button on videos**
and **On** (the site) in the popup bring it back.

### Many links at once

**Links on this page…** in the popup, or **Download links on this page…** in the context menu, opens a list of
everything the page leads to, with its pictures and videos. Filter it by type, search it, and choose with the check
boxes; with Shift, everything in between is chosen as well. The files go into a folder with the name of the page.

**Download selected links** in the context menu does the same with the selected part of a page, also with addresses
that are only written there as text.

### If the icon shows a "!"

It means that the browser withholds access to websites from the extension, so it sees no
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
| `cookies` | fetch files and videos that need you to be logged in |
| `webRequest` | tell form submissions from links, notice the streams (`.m3u8`, `.mpd`) that a player loads and, in Firefox, repeat a request with the same cookies |
| `webRequestBlocking` | hold a download back until the app has answered. Only Firefox grants it |
| Access to all websites | read those cookies and requests, whichever site a download comes from, and show the button on videos |
| `nativeMessaging` | talk to the app |
| `contextMenus` | add the context menu entries |
| `notifications` | tell you when a download from the context menu fails |
| `scripting` | run the scripts below in web pages |
| `storage` | remember the switches and, in memory only, the streams of open tabs |

**What runs in web pages.** Three small scripts, each with a switch of its own in the popup. A script whose switch is off
is in no page at all.

| Script | Switch | Does |
|---|---|---|
| `video-watch.js` | Button on videos | looks whether there is a video under the pointer, and loads the button only then |
| `alt-click.js` | Leave Alt+clicks to the browser | notices clicks with Alt held |
| `magnet-links.js` | Take over magnet links | notices clicks on magnet links. Chromium only, off at first |

They tell the extension the address and title of the page or post and the address of the video, nothing else, and only when
you open the panel or click.
The list of links and the videos in the popup are read when you open them. No page can press the button, read what the panel
shows, or see your cookies: these stay in the background of the extension, and pages only learn that something was clicked.
A click counts only where nothing of the page lies above the button or panel, and not right after they have appeared or
moved, so a page cannot have you press them without seeing them. Only a page that shows another one in a frame can cover
that frame, with everything in it.

Cookies go to the engine on your computer and from there only to the site they belong to.

## Faster downloads

A file comes over up to 8 connections at once, or as many as you choose. When one part is done, its connection
helps with the slowest of the others. A paused or interrupted download goes on where it was, also after a crash or
a restart.

If other servers have the same file, the app loads from the fastest of them at the same time:

- **Mirrors that the site names**, as many Linux distributions do.
- **Proxies for GitHub.** For files of public releases, `gh-proxy.com`, `gh-proxy.org` and `ghfast.top` help out if
  they are faster. These services belong to neither GitHub nor this project. They see your IP address and which
  file you load, but never cookies or logins. Files of private repositories never go there.
- **Mirrors of your own**: `ldm add URL --mirror URL2`, or the field for them when you add a download.

A server that you have not named yourself only takes part if a SHA-256 or SHA-512 checksum from the original site
can reveal a manipulated file. `ldm settings mirrors off`, or the switch in the settings of every app, leaves only
your own mirrors. `ldm settings github-proxies none` keeps the others but no proxies.

## More than web links

- **FTP.** Links that start with `ftp://` or `ftps://` work like all others, over several connections if the server
  allows them.
- **Many links at once.** Paste a whole text: the app finds the links in it. A pattern stands for many:
  `https://example.com/photo-[001-120].jpg`, `[1-9:2]` for every second one, `[a-f]`, or `{jpg,png}`. It also lists
  everything that a web page or an FTP folder leads to.
- **Logins.** Save a name and password for a server that asks for them. They stay on your computer, readable for
  you only, and go to that server and nobody else.
- **Links that have expired.** If a site refuses a link that has worked before, get a new one, or click the
  download in your browser once more. It goes on where it was, if the file is the same.
- **Proxies.** The engine uses the proxy of your system: that of Windows or the Mac, or `https_proxy` and the like in
  the environment, on Android that of the network. Or enter one in the settings, for HTTP or SOCKS5. Configuration scripts (PAC) do not work.
  Torrents reach other users directly, whatever proxy is set.

## Torrents

Paste a magnet link where links go, or open a `.torrent` file. The app lists the files first, so that you can
leave some out, also later. A torrent takes part in the queue, priorities and limits like every other download.

When it is complete, it is sent to others until they have got as much as you have loaded, or until nobody has
wanted anything for half an hour. Change that with `ldm settings seed-ratio`, limit it with `upload-limit`, or
pause the torrent to end it at once.

Everybody who loads or sends a torrent sees the addresses of the others; that is how it works. Private torrents
only talk to their own tracker. A port that is open in the router helps to find more users: set `torrent-port`,
or switch on `torrent-upnp` to let the engine ask the router. [docs/torrents.md](docs/torrents.md) tells how it
works and what is missing.

## Videos

Paste the address of a page with a video. The app shows what is there, and you choose the quality, subtitles, or only
the sound, also as MP3. Of a playlist or a channel, you choose the videos. A live stream is recorded until it ends or
you pause it.

This is the work of [yt-dlp](https://github.com/yt-dlp/yt-dlp) and FFmpeg, which know more than a thousand sites. If
they are not on your computer, the app asks before it fetches them from their projects on GitHub, about 80 to 100 MB,
and keeps its own copies up to date. The Android app has brought them along. Videos are fetched without your login, unless the site insists on one and you
have added the video from the browser. Videos with copy protection (DRM) cannot be fetched, and the iPhone allows none of
this. [docs/videos.md](docs/videos.md) tells how it works and what is not possible.

Load only what you may: the rights of the authors and the rules of the site hold here as well.

## Times, folders and archives

All of this is in the settings of the app, and in `ldm settings`:

- **Hours for downloads.** Outside of them, downloads wait, such as for the cheap or quiet hours of the night. What you
  resume by hand runs at once. A single download can also start at a time of its own.
- **Slow mode**, with a lower limit at certain hours or whenever you switch it on.
- **When everything is done**, the computer can sleep or shut down. It announces that a minute before.
- **Categories.** Videos, music, documents and others can go into folders of their own. Change the categories, their
  file types and folders as you like.
- **Unpack archives** into a folder next to them: ZIP, 7z and tar with all usual compressions. Archives with a password
  and RAR archives need another program.
- **Start at login**, so that planned and unfinished downloads go on by themselves, and **stay awake** while
  something is loading.
- **Run a program after each download**, such as a virus scanner. `{file}` in its arguments stands for the file.
- **More trackers** for public torrents, from a list that is kept up to date.

On phones, there is nothing of what concerns the whole device.

## Command line

`ldm` alone opens a full screen, if it runs in a terminal; `ldm tui LINK` opens it with a form for that link.

```
  Downloads   Statistics   Settings            ↑ 1.1 MB/s  ↓ 28.5 MB/s   ▆▆▇▇████▇▇▆▆▆▇▇█
  All 8   Active 6   Finished 2   │ Videos 1   Documents 1   Archives 3
    Name                                        Progress              Speed    Time left
  ○ annual-report-2026.pdf                      Queued
▌ ↓ ubuntu-26.04-desktop-amd64.iso ▲            ━━━━━─────  51%   16.7 MB/s   2 min 46 s
  ↓ debian-13.2.0-amd64-DVD-1.iso               ━━╸───────  28%    9.3 MB/s   4 min 57 s
  ↓ museum-scans-1890-1920.tar ▼                ━━━╸──────  38%    2.5 MB/s   1 h 14 min
  ↑ Alpine Images 3.23                          Seeding · 1.1 MB/s
  ‖ lecture-07-compilers.mkv                    ━━━━╸─────  45%  Paused
  ✗ old-backup.tar.gz                           Failed: the server answered 404 Not Fou…
  ✓ holiday-2026.zip                            Completed · 812.0 MB · Verified
──────────────────────────────────────────────────────────────────────────────────────────
 ubuntu-26.04-desktop-amd64.iso
 ↓ Downloading · 2.9 GB of 5.7 GB · 16.7 MB/s · 2 min 46 s left
 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━╸───────────────────────────────────────  51%

 Speed  average 13.8 MB/s, highest 18.3 MB/s                                            ┃
  20 MB/s ▔ ▔ ▔ ▔ ▔ ▁ ▔ ▔ ▔ ▔ ▔▁▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ▔ ┃
                   ▁█▅        ▂█▄ ▁      ▃█▃ ▂      ▄█▃▁▂      ▅▇▂▂▃      ▆▆▂▃▂      ▆▅ ┃
           ▇▇▆  ▁▄▃█████▆  ▁▃▃█████▅  ▂▂▃█████▄  ▂▁▃█████▃  ▂ ▃█████▂  ▂ ▄█████▁  ▁ ▅██ ┃
           ███▅▂█████████▄▃█████████▄▄█████████▃▅█████████▃▆█████████▃▇█▇███████▄██▇███ ┃
  10 MB/s ▔████████████████████████████████████████████████████████████████████████████ ┃
           ████████████████████████████████████████████████████████████████████████████ ┃
           ████████████████████████████████████████████████████████████████████████████ ┃
           ████████████████████████████████████████████████████████████████████████████ ┃
          5 min 8 s ago                                                             now ┃
                                                                                        ┃
 Parts  8 connections, ► marks where they are                                           ┃
 ██████████▓►░░░░░░░░░▓██████████►░░░░░░░░░░██████████▓►░░░░░░░░░▓██████████►░░░░░░░░░░ ┃
 ██████████▓►░░░░░░░░░▓██████████►░░░░░░░░░░██████████▓►░░░░░░░░░▓██████████►░░░░░░░░░░ ┃
                                                                                        │
 Sources                                                                                │
 ● releases.example.org                                4 connections     9.9 MB/s   60% │
 ● ftp.example.net                             mirror  4 connections     6.6 MB/s   38% │
 ○ mirror.example.edu                          mirror  too slow                      0% │
   20 times slower than the others                                                      │
 ○ gh-proxy.example.com                        proxy   not in use                       │
 Tab Details  Space Pause  m Menu  a Add  d Remove  + Higher  ? Help  q Quit
```

In a small window, from about 60 columns and 15 lines, the details are a page of their own; in a wide one they
stand next to the list. It uses the colours of your terminal, and does without them if `NO_COLOR` is set. It
works over SSH and in tmux. Closing it does not stop the downloads.

| Key | |
|---|---|
| `m` | menu with everything that is possible with this download and with all of them |
| Arrows or `j` `k`, `Page Up`, `Page Down`, `Home`, `End` | move |
| `Enter`, `Tab`; `Esc` | go to the details and back. `←` `→` show the files and peers of a torrent |
| `a`, or paste a link | add downloads: several links, a folder, a priority, a time to start and more. For a torrent, choose its files |
| `p` | choose from everything that a web page leads to |
| `Space` | pause or resume, or try a failed one again. For a file of a torrent: fetch it or not |
| `+` `-`, `<` `>` | priority; earlier or later among those that wait |
| `@`, `!` | start at a certain time; start now |
| `d`, `x` | remove from the list; cancel. Both ask first |
| `n`, `M` | rename; move to another folder |
| `o`, `O`, `u` | open the file; open its folder; unpack an archive, or open what was unpacked |
| `b`, `L` | when a link has expired: get a new one in the browser, or enter it |
| `v` | look for a video, if a web page was downloaded instead |
| `l`, `y` | limit the speed, copy the link |
| `S`, `w` | slow mode; sleep or shut down when everything is done |
| `P` `R` `c` | pause all, resume all, clear the finished ones |
| `/`, `f`, `t` | search; show all, active or finished ones; show only one type |
| `s`, `,` | statistics: speed, the last days, free space; settings |
| `?`, `q` | all keys; quit |

The form knows what the links are. The page of a video offers its qualities and subtitles, a playlist its videos, and a
pattern such as `https://example.com/[001-120].jpg` counts as 120 links.

The bottom line shows the keys that apply right now. The mouse works, too; to select text, hold Shift.

### Commands

```sh
ldm add https://example.com/file.iso                 # start and return
ldm add https://example.com/file.iso -f              # start and show progress
ldm add URL1 URL2 --dir ~/Videos --limit 2M          # several files, limited to 2 MB/s each
ldm add 'https://example.com/[001-120].jpg' --folder Pictures   # 120 files in a new folder
ldm add --from-file links.txt --priority low         # one link per line; '-' reads standard input
ldm add URL --at 02:00 --unpack                      # later, and unpacked when it is complete
ldm add URL -o name.zip --cookie @cookies.txt        # secrets from a file, not visible in 'ps'
ldm add URL --checksum sha256:9f86d0... --mirror URL2

ldm video URL                                        # a video in the quality of the settings
ldm video URL --list                                 # which qualities and subtitles there are
ldm video URL --quality 1080 --subs en,bn            # or --audio, --mp3, --compatible
ldm video PLAYLIST --items 1-5,8                     # some of its videos, in a folder of their own
ldm video-tools install                              # the programs for that, yt-dlp and FFmpeg

ldm links URL                                        # what a web page leads to
ldm links URL --type document,video --match 2026 --add

ldm files debian.torrent                             # what a torrent holds
ldm add debian.torrent --files 1,3-5                 # also for a magnet link
ldm files 3 --select 2                               # change the choice later

ldm list
ldm info 3                                           # speed, parts, sources, dates, and what helps next
ldm follow                                           # progress of everything that is running
ldm pause 3
ldm resume all
ldm rename 3 better-name.zip
ldm move 3 4 ~/Archive
ldm renew 3 URL                                      # go on after a link has expired; or --from-browser
ldm unpack 3
ldm remove 3 --delete-file
ldm stats                                            # the last 7 days

ldm start 3 --at 'mon 02:00'                         # or --now, also outside of the hours for downloads
ldm queue 3 first                                    # up, down, last
ldm priority 3 4 high
ldm slow on
ldm when-done shut-down                              # once; 'nothing' stops it

ldm settings                                         # show all; 'ldm settings --help' explains them
ldm settings connections 16
ldm settings download-hours 'mon-fri 01:00-07:00'
ldm category Books --types epub,mobi --folder Books
ldm login files.example.org                          # asks for the name and the password
ldm proxy socks5h://127.0.0.1:1080
```

`ldm --help` lists everything, and `ldm add --help` the options of a command. `add`, `video`, `links` and all commands
that show something but `follow` print JSON with `--json`. In it, speeds are in bytes per second, times in Unix seconds,
and the files of a torrent have an `index` that starts at 0, unlike the numbers in the commands. A command exits with 0
on success, 1 if something failed and 2 if it was used wrongly.

A link whose download is complete is loaded once more. One that is still in the list, for example because it is running,
paused or has failed, does not come twice: the command prints the number of that download and exits with 0, and a failed
one is tried again. `--again` adds it all the same. A message on standard error says which of these it was.

Patterns can be numbers (`[001-120]`, `[1-9:2]`), letters (`[a-f]`) and words (`{jpg,png}`); put them in quotes, and use
`--literal` for a link that has such brackets in its name.

Others who use this computer can see the command line, so passwords never belong there: `ldm login` and `ldm proxy`
ask for them, and no command shows them again.

`make install` also installs completions. Bash with the `bash-completion` package and fish find them by themselves.
For zsh, add this to `~/.zshrc`, before `compinit` is called:

```sh
fpath=(~/.local/share/zsh/site-functions $fpath)
```

## Files on Linux

| | |
|---|---|
| Finished downloads | your download folder, or the `download-dir` setting. Unfinished ones end in `.part` |
| Settings, list, log | `~/.local/state/libre-download-manager` |
| Programs | `~/.local/bin/ldm`, `ldmd`, `ldm-gtk`, `ldm-native-host` |
| Extension | `~/.local/share/libre-download-manager/extension` |
| Completions | `bash-completion/completions/ldm`, `zsh/site-functions/_ldm` and `fish/vendor_completions.d/ldm.fish` in `~/.local/share` |
| Start at login | `~/.config/autostart/io.github.habibium.LibreDownloadManager.Engine.desktop`, if you want that |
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
make test-linux-ui          # uses the Linux app like a person would; see apps/linux/README.md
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
[docs/protocol.md](docs/protocol.md) the local API, [docs/design.md](docs/design.md) how all apps should look,
[docs/releasing.md](docs/releasing.md) how to make a release. The
[Linux app](apps/linux/README.md) and the [Windows app](apps/windows/README.md) have a README of their own.

[CONTRIBUTING.md](CONTRIBUTING.md) tells how to take part, and [SECURITY.md](SECURITY.md) how to report a security
problem.

## License

Free software under the GNU General Public License, [version 3](LICENSE) or later, with an
[additional permission](LICENSE-EXCEPTION) for the parts of Windows that the Windows app brings along.

The packages contain libraries of other projects. Their licenses are in [licenses](licenses), and in every package: in
`~/.local/share/libre-download-manager/licenses` on Linux, in the folder `licenses` of the program on Windows, in
`Contents/Resources` of the Mac app, and under **Settings › About** on Android.
