#!/bin/bash
# Builds the Rust parts of the Apple apps on a Mac.
# Usage: build-rust.sh [macos] [ios]     (both without an argument)
#
#   macos   ldmd, ldm and ldm-native-host for both kinds of Mac, into build/programs
#   ios     the engine as an XCFramework with its Swift bindings, into LdmPhone/Generated
set -euo pipefail
cd "$(dirname "$0")/.."
apple=$PWD
root=$(cd ../.. && pwd)
target=${CARGO_TARGET_DIR:-$root/target}

if [ $# -eq 0 ]; then set -- macos ios; fi

# The same as in project.yml.
export MACOSX_DEPLOYMENT_TARGET=14.0 IPHONEOS_DEPLOYMENT_TARGET=17.0

build_programs() {
    local triples=(aarch64-apple-darwin x86_64-apple-darwin) programs=(ldmd ldm ldm-native-host)
    rustup target add "${triples[@]}"
    for triple in "${triples[@]}"; do
        (cd "$root" && cargo build --release --locked --target "$triple" -p ldmd -p ldm-cli -p ldm-native-host)
    done
    mkdir -p build/programs
    for program in "${programs[@]}"; do
        lipo -create -output "build/programs/$program" \
            "$target/aarch64-apple-darwin/release/$program" "$target/x86_64-apple-darwin/release/$program"
    done
}

build_library() {
    # The last one lets the package's tests run on this Mac.
    local triples=(aarch64-apple-ios aarch64-apple-ios-sim "$(uname -m | sed 's/arm64/aarch64/')-apple-darwin")
    local generated=LdmPhone/Generated work arguments=()
    work=$(mktemp -d)
    rustup target add "${triples[@]}"
    for triple in "${triples[@]}"; do
        (cd "$root" && cargo rustc --release --locked --target "$triple" -p ldm-ffi --lib --crate-type staticlib)
    done

    # The bindings are read from a library with symbols, which the release build does not have.
    (cd "$root" && cargo build --locked -p ldm-ffi --features bindgen)
    (cd "$root" && "$target/debug/uniffi-bindgen" generate "$target/debug/libldm_ffi.dylib" \
        --language swift --no-format --out-dir "$work")
    mkdir "$work/headers"
    mv "$work/LDMEngineFFI.h" "$work/headers/"
    mv "$work/LDMEngineFFI.modulemap" "$work/headers/module.modulemap"

    rm -rf "$generated"
    mkdir -p "$generated/LDMEngine"
    mv "$work/LDMEngine.swift" "$generated/LDMEngine/"
    for triple in "${triples[@]}"; do
        arguments+=(-library "$target/$triple/release/libldm_ffi.a" -headers "$work/headers")
    done
    xcodebuild -create-xcframework "${arguments[@]}" -output "$apple/$generated/LDMEngineFFI.xcframework"
    rm -rf "$work"
}

for part in "$@"; do
    case $part in
        macos) build_programs ;;
        ios) build_library ;;
        *)
            echo "usage: $0 [macos] [ios]" >&2
            exit 2
            ;;
    esac
done
