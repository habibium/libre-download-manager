#!/bin/bash
# Builds the Apple apps on a Mac. Needs Xcode 26 or newer, Rust (rustup) and XcodeGen.
# Usage: build.sh [macos] [ios]          (both without an argument)
#
# Results in build/dist:
#   Libre-Download-Manager-<version>.dmg   universal, for macOS 14 and later
#   LibreDownloadManager.ipa               only with LDM_TEAM_ID
#
# Without these variables the Mac app is signed ad hoc, which runs on this Mac; on others, users have
# to allow it in the system settings:
#   LDM_SIGN_IDENTITY     "Developer ID Application: …" from the keychain
#   LDM_NOTARY_PROFILE    credentials stored with `xcrun notarytool store-credentials`
#   LDM_TEAM_ID           signs the iOS app and exports it for LDM_EXPORT_METHOD
#   LDM_EXPORT_METHOD     debugging (default), release-testing or app-store-connect
#   LDM_BUILD_NUMBER      CFBundleVersion, 1 by default
#   LDM_JOBS              how many programs compile at the same time, by default as many as there are cores
set -euo pipefail
cd "$(dirname "$0")/.."

if [ $# -eq 0 ]; then set -- macos ios; fi

version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' ../../Cargo.toml)
app="Libre Download Manager.app"
identifier=io.github.habibium.LibreDownloadManager
dist=build/dist

jobs=()
if [ -n "${LDM_JOBS:-}" ]; then
    jobs=(-jobs "$LDM_JOBS")
    export CARGO_BUILD_JOBS=$LDM_JOBS
fi

xcode() {
    xcodebuild -project LibreDownloadManager.xcodeproj -derivedDataPath build/derived ${jobs[@]+"${jobs[@]}"} "$@" \
        CURRENT_PROJECT_VERSION="${LDM_BUILD_NUMBER:-1}"
}

sign() {
    local options=(--force --options runtime --sign "${LDM_SIGN_IDENTITY:--}")
    # The time stamp of an ad-hoc signature would mean nothing.
    if [ -n "${LDM_SIGN_IDENTITY:-}" ]; then options+=(--timestamp); fi
    codesign "${options[@]}" "$@"
}

# Waits for Apple's answer and attaches it, so that the file also opens without a network.
notarize() {
    if [ -z "${LDM_NOTARY_PROFILE:-}" ]; then return; fi
    xcrun notarytool submit "$1" --keychain-profile "$LDM_NOTARY_PROFILE" --wait
    xcrun stapler staple "${2:-$1}"
}

build_mac() {
    xcode -scheme macOS -configuration Release -destination "generic/platform=macOS" \
        ARCHS="arm64 x86_64" ONLY_ACTIVE_ARCH=NO build
    rm -rf "${dist:?}/$app"
    ditto "build/derived/Build/Products/Release/$app" "$dist/$app"

    # From the inside out: the signature of the app covers those of its programs.
    # The engine asks System Events to shut down, alone or on behalf of the app.
    local events=(--entitlements macOS/App.entitlements)
    for program in ldm ldm-native-host; do
        sign --identifier "$identifier.$program" "$dist/$app/Contents/MacOS/$program"
    done
    sign --identifier "$identifier.ldmd" "${events[@]}" "$dist/$app/Contents/MacOS/ldmd"
    sign "${events[@]}" "$dist/$app"
    codesign --verify --deep --strict --verbose=2 "$dist/$app"
    for program in "$app" ldmd ldm ldm-native-host; do
        # One at a time: the lipo of Xcode 27 takes a second one for a file.
        for architecture in arm64 x86_64; do
            lipo "$dist/$app/Contents/MacOS/${program%.app}" -verify_arch "$architecture"
        done
    done
    # XcodeGen leaves the icon out without a word if it does not find its presets.
    for resource in extension/manifest.json AppIcon.icns Assets.car LICENSE rust-libraries.txt; do
        if [ ! -s "$dist/$app/Contents/Resources/$resource" ]; then
            echo "The app lacks $resource" >&2
            exit 1
        fi
    done
    for program in ldmd ldm ldm-native-host; do
        if grep -q -a -F "$HOME/" "$dist/$app/Contents/MacOS/$program"; then
            echo "$program names folders of this Mac" >&2
            exit 1
        fi
    done

    if [ -n "${LDM_NOTARY_PROFILE:-}" ]; then
        ditto -c -k --keepParent "$dist/$app" build/notarize.zip
        notarize build/notarize.zip "$dist/$app"
    fi
    make_image "$dist/Libre-Download-Manager-$version.dmg"
}

make_image() {
    local image=$1 folder
    folder=$(mktemp -d)
    ditto "$dist/$app" "$folder/$app"
    ln -s /Applications "$folder/Applications"
    rm -f "$image"
    # Fails now and then because the system still looks at the files.
    for attempt in 1 2 3; do
        if hdiutil create -volname "Libre Download Manager" -srcfolder "$folder" -fs APFS -format ULMO "$image"; then
            break
        elif [ "$attempt" -eq 3 ]; then
            exit 1
        fi
        sleep 5
    done
    rm -rf "$folder"
    if [ -n "${LDM_SIGN_IDENTITY:-}" ]; then
        codesign --force --timestamp --sign "$LDM_SIGN_IDENTITY" "$image"
    fi
    notarize "$image"
    hdiutil verify "$image"
}

build_phone() {
    if [ -z "${LDM_TEAM_ID:-}" ]; then
        # Shows that it builds for real devices. Only a signed app can be installed.
        xcode -scheme iOS -configuration Release -destination "generic/platform=iOS" \
            CODE_SIGNING_ALLOWED=NO build
        return
    fi
    xcode -scheme iOS -configuration Release -destination "generic/platform=iOS" \
        -archivePath build/iOS.xcarchive -allowProvisioningUpdates \
        DEVELOPMENT_TEAM="$LDM_TEAM_ID" CODE_SIGN_STYLE=Automatic CODE_SIGN_IDENTITY="Apple Development" archive
    cat >build/export.plist <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>method</key>
    <string>${LDM_EXPORT_METHOD:-debugging}</string>
    <key>teamID</key>
    <string>$LDM_TEAM_ID</string>
</dict>
</plist>
PLIST
    xcodebuild -exportArchive -archivePath build/iOS.xcarchive -exportOptionsPlist build/export.plist \
        -exportPath "$dist" -allowProvisioningUpdates
}

# Keeps the folders of this Mac out of the programs.
root=$(cd ../.. && pwd)
RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
RUSTFLAGS+=" --remap-path-prefix=$(cd "$root" && rustc --print sysroot)=/rust --remap-path-prefix=$root=."
export RUSTFLAGS

scripts/build-rust.sh "$@"
scripts/generate.sh
mkdir -p "$dist"
for part in "$@"; do
    case $part in
        macos) build_mac ;;
        ios) build_phone ;;
        *)
            echo "usage: $0 [macos] [ios]" >&2
            exit 2
            ;;
    esac
done
ls -lh "$dist"
