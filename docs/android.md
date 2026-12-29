# Android

The app in `apps/android` is written in Kotlin with Jetpack Compose and runs on Android 11 (API 30) and
newer. It contains the engine as a library, `crates/ldm-ffi`; there is no separate background process as on
Linux.

## Build

You need

- Rust with the Android targets:
  `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`
- a JDK from 17 to 27
- the Android SDK, with `ANDROID_HOME` set or `sdk.dir` in `apps/android/local.properties`, and in it

  ```sh
  sdkmanager "platforms;android-37.2" "build-tools;36.0.0" "ndk;30.0.16248370"
  ```
- for the [programs for videos](#programs-for-videos) `make`, `curl`, `tar` with xz, `zip`, `unzip` and a C compiler, as Linux
  and the Mac have them

```sh
cd apps/android
./gradlew assembleRelease
```

This compiles the engine for each ABI, generates its Kotlin side and puts the APKs into
`app/build/outputs/apk/release`:

| File | For |
|---|---|
| `app-arm64-v8a-release.apk` | nearly every phone and tablet |
| `app-armeabi-v7a-release.apk` | old 32-bit devices |
| `app-x86_64-release.apk` | emulators and Chromebooks |
| `app-universal-release.apk` | all of them, at two and a half times the size |

`-Pldm.abis=arm64-v8a` builds for one ABI only, which is quicker. `-Pldm.videos=false` leaves out the programs for videos.

## Sign

Android installs an update only if it is signed with the same key as the version before. Without a key of
your own, the build uses the debug key that the Android tools have created in `~/.android/debug.keystore`.
Such an APK installs and works like any other, but only builds from your computer can update it. Do not
hand it out.

For a key of your own, create one once and keep it safe:

```sh
keytool -genkeypair -v -keystore ~/ldm.jks -alias ldm -keyalg RSA -keysize 4096 -validity 10000
```

Then name it in `apps/android/keystore.properties`, which git ignores, or in environment variables of the
same names, which take precedence:

```properties
LDM_KEYSTORE=/home/me/ldm.jks
LDM_KEYSTORE_PASSWORD=...
LDM_KEY_ALIAS=ldm
# Only if it differs from the password of the keystore
LDM_KEY_PASSWORD=...
```

If only some of them are set, the build stops. `apksigner verify --print-certs FILE.apk` shows which key was
used; the debug key calls itself `CN=Android Debug`.

## Install

```sh
adb install app/build/outputs/apk/release/app-arm64-v8a-release.apk
```

or copy the APK to the device and open it there. Android then asks whether the app you opened it with may
install others.

## Test

```sh
./gradlew testDebugUnitTest lintDebug      # no device needed
```

The tests on a device or emulator download from the test server of this repository. They remove every
download of the app they run in, and they switch Wi-Fi and mobile data off and on.
They have to pass on small screens as well: GitHub runs them on 320 × 640 units, which is what
`avdmanager create avd` makes without a `--device`.

```sh
cargo run -p ldm-testserver &              # port 8800
adb reverse tcp:8800 tcp:8800
./gradlew connectedDebugAndroidTest
```

The tests of videos need no site on the internet: they use the programs in the app with a page on the device. The tests of
torrents are skipped unless something offers one. `offer` prints the command that forwards its
ports:

```sh
cargo run -p ldm-torrent --example offer & # port 8802 and three others
```

Debug builds hold a made-up engine to look at the screens with varied or extreme data (`mixed`, `extreme`,
`waiting`, `empty`). Stop the app first, because a process keeps its engine:

```sh
adb shell am force-stop io.github.habibium.libredownloadmanager
adb shell am start -n io.github.habibium.libredownloadmanager/.DemoActivity -e scene extreme
```

The same activity plans a real download, to see whether the system wakes the app. `dumpsys deviceidle force-idle` makes it as
hard as it gets:

```sh
adb shell am start -n io.github.habibium.libredownloadmanager/.DemoActivity -e link http://127.0.0.1:8800/background.bin -e seconds 60
```

## How it works

**Background.** While something is running or queued, a job started by the user (Android 14 and newer) or a
foreground service of the type `dataSync` (before) keeps the process alive, without the short limits of
other background work. The system starts the job again after a restart of the device or an update of the
app; the service has a receiver for that. If neither may run and no window is open, the engine is put on
hold: it saves its progress and waits. Should the system end the process all the same, the engine continues
from its saved state as soon as the system starts the job again or the user opens the app. After **Stop** in
Android's list of active apps, only the latter helps.

**Plans.** What only waits for its time, or for the hours for downloads, needs neither a job nor a notification. The app sets an
alarm instead, and sets it again after a restart. What Android then allows depends on one permission, "Alarms & reminders":

| | With it | Without it, as after the installation from Android 14 on |
|---|---|---|
| The alarm comes | on time | up to an hour late |
| The downloads run in | a foreground service, up to six hours a day from Android 15 on, then as on the right | a job that has to stop after some minutes and goes on later |
| While the device lies still, unplugged | yes | no, only in the short breaks that Android makes, or once it is charging or in use |

The app offers the way to that setting where a time is chosen. A job without a time limit, as for other downloads, may only be
started while somebody uses the app. WorkManager would change nothing, because it works with the same jobs and alarms.

A complete torrent counts as running while it is sent to others. That ends by itself, at the latest 30 minutes
after the last one wanted something.

**Network.** The app watches the default network. Without one, or on a metered one if only Wi-Fi is allowed,
the engine is on hold as well. Its downloads go back to the queue and do not use up their retries, and torrents
send nothing. The proxy of the network is known only to apps, so this one passes it on to the engine.

**Storage.** The engine needs plain paths, because it writes to several places of a file at once and renames
it at the end. Android gives apps such access to `Download` and `Documents` only, so the choice of folders
ends there. Folders on SD cards and those of other apps are not offered. The app asks for no access to other
files.

**Certificates** are checked by Android, through `rustls-platform-verifier`. Its Kotlin half comes from the
project's own Maven repository in the version that `Cargo.lock` names. Certificate authorities that the user
has installed count, as they do in browsers.

**Links** arrive through the share sheet, the clipboard, or from apps that open a link together with the type
of its file. Firefox does that for downloads if *Manage downloads with another app* is on in its download
settings; it passes no cookies, so files behind a login do not work this way. Ordinary links carry no type
and stay with the browser. Magnet links and `.torrent` files open the app too, or let the user choose if there
are other apps for them. Whatever arrives only fills in the form. A page that was shared is looked at for a video.

**New links.** Android tells no app what is clicked in a browser. After "Get new link", the user shares the link with this app, and
the form asks whether it is the one for the download that waits.

**Clipboard.** Android shows a note whenever an app reads it. So the app first asks only for the description of what is there, which
says since Android 12 whether it looks like a link, and offers it once. It reads the link when the user takes the offer.

**Removing** hides an entry and pauses it. The engine removes it once the offer to undo that is gone, or the app
is left. Should the process end before, the entry is back.

**Language.** The app speaks English. It takes the direction of the layout from the system, but not the digits.

**Servers at home** need a permission of their own on Android 17 and newer. The app asks for it when a link
leads to one.

**State** lives in the app's `no_backup` folder and never leaves the device through a backup.

## Programs for videos

[videos.md](videos.md#phones) tells what they do. Android starts programs only from the folder with the libraries of the app, and unpacks
only files called `lib*.so` into it. So `apps/android/programs/build.sh` makes such files, for each ABI:

| File | Is | From | Licence |
|---|---|---|---|
| `libpython.so` | The program, a few lines around the library | [`python.c`](../apps/android/programs/python.c) | ours |
| `libpython3.*.so`, `libpy_*.so`, `libssl_python.so`, `libcrypto_python.so` | Python 3.14.11 with its modules, and OpenSSL 3.5 | [python.org](https://www.python.org/downloads/android/) | PSF, Apache 2.0 |
| the same for `armeabi-v7a` | Python 3.11.17, because python.org does not build for 32 bits | [Chaquopy](https://github.com/chaquo/chaquopy/tree/master/target) on Maven Central | PSF, Apache 2.0, MIT |
| `libstdlib.so` | An archive with the part of Python that is written in Python, without tests and tools, and the licences | the same | PSF |
| `libytdlp.so` | An archive with yt-dlp 2026.12.12, as it is in the release | [yt-dlp](https://github.com/yt-dlp/yt-dlp/releases) | Unlicense |
| `libffmpeg.so` | FFmpeg 9.1 with LAME 3.100, compiled here | [ffmpeg.org](https://ffmpeg.org/download.html), [lame.sourceforge.io](https://lame.sourceforge.io) | LGPL 3, LGPL 2 |
| `libqjs.so` | QuickJS-ng 0.19.0, compiled here | [quickjs-ng](https://github.com/quickjs-ng/quickjs) | MIT |

The script fetches each file once, into `caches/ldm-programs` of Gradle, and stops if its SHA-256 is not the one that it names. The
signature of FFmpeg and the hashes that python.org has signed were compared when these versions were chosen. All of these licences
go together with the GPL 3. Their texts are in `libstdlib.so`, and the app shows them under **Settings › About**.

What they add to the download of the app for `arm64-v8a`, which has 6.2 MB without them and 19.5 MB with them:

| Python with its modules | yt-dlp | The rest of Python | OpenSSL | FFmpeg | QuickJS-ng |
|---|---|---|---|---|---|
| 3.6 MB | 2.9 MB | 2.4 MB | 2.1 MB | 1.7 MB | 0.5 MB |

There is one edition of the app, with videos. Two of them would have the same name in the system and replace each other, so that
whoever takes the wrong file for an update would lose the videos or wonder where they are. For comparison, Seal 1.13.1 has 43 MB and
YTDLnis 1.9.2 has 71.

- **No packages of others for all of it.** [youtubedl-android](https://github.com/yausername/youtubedl-android), which Seal uses, is from
  November 2025, and has an FFmpeg with everything, 35 MB for each ABI. Those of YTDLnis are recent, but as large, and built by hand on
  somebody's computer. Termux deletes old versions, so nobody could build this app again after some weeks.
- **FFmpeg** has only what joins picture and sound, converts sound and subtitles, and records live streams. It shares OpenSSL with
  Python.
- **Nothing is unpacked by the app.** Python reads its modules and yt-dlp from the archives. A small addition, `sitecustomize.py`, finds
  the compiled ones among the libraries, and keeps in the cache of the app what Python has compiled from the archives. Without
  that, every start would take seconds.
- **Certificates.** These programs do not ask Android, so the app writes down those that Android and the user trust.
- **Updates.** Only yt-dlp has to follow the sites. The engine puts newer versions into a private folder, see
  [videos.md](videos.md#phones). Everything else is renewed with the app: change the version and the hash in `build.sh`.
- **No variables needed.** `libpython.so` and `libffmpeg.so` look for their libraries next to themselves. The Python for 32 bits lacks its
  own name, without which Android does not recognise it, so `build.sh` puts a tiny library with that name in front.
- **Trying other processors.** The emulator runs the APK for `arm64-v8a` on Android 15 (`adb install --abi arm64-v8a`), slowly but with
  everything. That for `armeabi-v7a` installs on images of Android 11, but their translator cannot start programs from an app of
  32 bits. The programs themselves run there from `/data/local/tmp`.
- yt-dlp needs Python 3.11 at least. Once it asks for more, `armeabi-v7a` keeps its last version for that.
