#!/bin/bash
# Draws the views of the Mac app into build/pictures, against an engine that pretends. No window appears.
# Needs build-rust.sh macos before, and `cargo build -p ldm-demo`.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$(cd ../.. && pwd)
demo=${CARGO_TARGET_DIR:-$root/target}/debug/ldm-demo
derived=${LDM_DERIVED:-build/derived}
results=$PWD/build/pictures

scripts/generate.sh
xcodebuild -project LibreDownloadManager.xcodeproj -scheme macOSPictures -destination "platform=macOS,arch=$(uname -m)" \
    -derivedDataPath "$derived" -quiet build
mkdir -p "$results"
work=$(mktemp -d /tmp/ldm-pictures.XXXX)
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$work"' EXIT
export LDM_STATE_DIR=$work/state
# Settings of the app and the made-up downloads stay out of the real home folder.
mkdir -p "$work/home/Downloads" "$work/home/Library/Preferences"
export HOME=$work/home CFFIXED_USER_HOME=$work/home
for scene in everyday empty; do
    "$demo" "$scene" &
    engine=$!
    until [ -S "$LDM_STATE_DIR/engine.sock" ]; do sleep 0.1; done
    "$derived/Build/Products/Debug/macOSPictures" "$scene" "$results"
    kill "$engine"
    rm -rf "$LDM_STATE_DIR"
done
ls "$results"
