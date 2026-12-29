
### Which file

| System | File | |
|---|---|---|
| Linux, x86-64 | `…-linux-x86_64.tar.gz` | Unpack it and run `./install.sh`. The app needs libadwaita 1.8 or newer |
| Windows 10 and 11 | `…-x64-setup.exe`, for ARM processors `…-arm64-setup.exe` | Windows warns because the file is not signed: **More info › Run anyway** |
| Mac, macOS 14 or newer | `….dmg` | Allow it once under **System Settings › Privacy & Security** |
| Android 11 or newer | `…-android-arm64-v8a.apk`, `…-android-universal.apk` if that does not fit | Open it on the device |
| Chrome, Edge, Brave, Vivaldi | `…-chromium.zip` | The apps for computers bring this extension along |
| Firefox | `…-firefox.xpi` | The same. Not signed by Mozilla, so only some editions keep it |

`SHA256SUMS` lets you check a file: `sha256sum --check --ignore-missing SHA256SUMS`. The README explains the rest.

The source code of everything is in this repository at the tag of the release. The Android app also contains FFmpeg, LAME
and other programs: [this script](https://github.com/habibium/libre-download-manager/blob/main/apps/android/programs/build.sh)
names where their source code is and builds them.
