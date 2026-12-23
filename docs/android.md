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
| `app-universal-release.apk` | all of them, at nearly twice the size |

`-Pldm.abis=arm64-v8a` builds for one ABI only, which is quicker.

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

The tests of torrents are skipped unless something offers one. `offer` prints the command that forwards its
ports:

```sh
cargo run -p ldm-torrent --example offer & # port 8802 and three others
```

Debug builds hold a made-up engine to look at the screens with varied or extreme data (`mixed`, `extreme`,
`empty`). Stop the app first, because a process keeps its engine:

```sh
adb shell am force-stop io.github.habibium.libredownloadmanager
adb shell am start -n io.github.habibium.libredownloadmanager/.DemoActivity -e scene extreme
```

## How it works

**Background.** While something is running or queued, a job started by the user (Android 14 and newer) or a
foreground service of the type `dataSync` (before) keeps the process alive, without the short limits of
other background work. The system starts the job again after a restart of the device or an update of the
app; the service has a receiver for that. If neither may run and no window is open, the engine is put on
hold: it saves its progress and waits. Should the system end the process all the same, the engine continues
from its saved state as soon as the system starts the job again or the user opens the app. After **Stop** in
Android's list of active apps, only the latter helps.

A complete torrent counts as running while it is sent to others. That ends by itself, at the latest 30 minutes
after the last one wanted something.

**Network.** The app watches the default network. Without one, or on a metered one if only Wi-Fi is allowed,
the engine is on hold as well. Its downloads go back to the queue and do not use up their retries, and torrents
send nothing.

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
are other apps for them. Whatever arrives only fills in the form.

**Removing** hides an entry and pauses it. The engine removes it once the offer to undo that is gone, or the app
is left. Should the process end before, the entry is back.

**Language.** The app speaks English. It takes the direction of the layout from the system, but not the digits.

**Servers at home** need a permission of their own on Android 17 and newer. The app asks for it when a link
leads to one.

**State** lives in the app's `no_backup` folder and never leaves the device through a backup.
