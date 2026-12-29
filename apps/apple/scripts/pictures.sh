#!/bin/bash
# Draws the views of the apps into build/pictures, with made-up downloads. No window appears.
# Usage: pictures.sh [macos] [ios]     (macos without an argument)
#
#   macos   needs build-rust.sh macos before, and `cargo build -p ldm-demo`
#   ios     needs build-rust.sh ios before; makes an iPhone and an iPad of its own, one after the other,
#           because the first start of a simulator keeps the whole Mac busy
set -euo pipefail
cd "$(dirname "$0")/.."
root=$(cd ../.. && pwd)
demo=${CARGO_TARGET_DIR:-$root/target}/debug/ldm-demo
derived=${LDM_DERIVED:-build/derived}
results=$PWD/build/pictures
app=io.github.habibium.LibreDownloadManager.pictures

if [ $# -eq 0 ]; then set -- macos; fi

work=$(mktemp -d /tmp/ldm-pictures.XXXX)
engine=""
simulator=""
cleanup() {
    if [ -n "$engine" ]; then kill "$engine" 2>/dev/null || true; fi
    if [ -n "$simulator" ]; then xcrun simctl --set "$work" delete "$simulator" || true; fi
    rm -rf "$work"
}
trap cleanup EXIT

build() {
    xcodebuild -project LibreDownloadManager.xcodeproj -scheme "$1" -destination "$2" -derivedDataPath "$derived" \
        ONLY_ACTIVE_ARCH=YES ARCHS="$(uname -m)" -quiet build
}

draw_mac() {
    build macOSPictures "platform=macOS,arch=$(uname -m)"
    export LDM_STATE_DIR=$work/state
    # What the pretended engine calls its download folder.
    mkdir -p "$work/home/Downloads"
    for scene in everyday empty; do
        HOME=$work/home "$demo" "$scene" &
        engine=$!
        until [ -S "$LDM_STATE_DIR/engine.sock" ]; do
            kill -0 "$engine"
            sleep 0.1
        done
        HOME=$work/home "$derived/Build/Products/Debug/macOSPictures" "$scene" "$results"
        kill "$engine"
        engine=""
        rm -rf "$LDM_STATE_DIR"
    done
}

draw_phone() {
    build iOSPictures "generic/platform=iOS Simulator"
    local runtime type kind screen look
    runtime=$(xcrun simctl list runtimes available | sed -n 's/^iOS .* - \(.*\)$/\1/p' | tail -1)
    for kind in iPhone-17 iPad-Air-11-inch-M3; do
        type=com.apple.CoreSimulator.SimDeviceType.$kind
        simulator=$(xcrun simctl --set "$work" create "ldm-$kind" "$type" "$runtime")
        xcrun simctl --set "$work" bootstatus "$simulator" -b
        xcrun simctl --set "$work" install "$simulator" "$derived/Build/Products/Debug-iphonesimulator/iOSPictures.app"
        for look in light dark; do
            xcrun simctl --set "$work" ui "$simulator" appearance "$look"
            for screen in list plans add add-many page details expired webpage rename link start folder settings \
                settings-categories settings-speed settings-network; do
                SIMCTL_CHILD_LDM_PICTURE=$screen xcrun simctl --set "$work" launch --terminate-running-process \
                    "$simulator" "$app" >/dev/null
                sleep 3
                xcrun simctl --set "$work" io "$simulator" screenshot "$results/${kind%%-*}-$look-$screen.png"
            done
        done
        xcrun simctl --set "$work" shutdown "$simulator"
        xcrun simctl --set "$work" delete "$simulator"
        simulator=""
    done
}

scripts/generate.sh
mkdir -p "$results"
for part in "$@"; do
    case $part in
        macos) draw_mac ;;
        ios) draw_phone ;;
        *)
            echo "usage: $0 [macos] [ios]" >&2
            exit 2
            ;;
    esac
done
ls "$results"
