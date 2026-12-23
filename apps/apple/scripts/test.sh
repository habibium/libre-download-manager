#!/bin/bash
# Tests the Apple apps on a Mac, after build-rust.sh.
# Usage: test.sh [rust] [packages] [macos] [ios]     (all without an argument)
#
#   rust       the engine and the programs
#   packages   the Swift packages against the real engine
#   macos      the Mac app, driven like a user would, against an engine of its own
#   ios        the iOS app in a new iPhone and a new iPad simulator
#
# Screenshots end up in build/screenshots, complete results in build/results.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$(cd ../.. && pwd)
programs=${CARGO_TARGET_DIR:-$root/target}/debug

if [ $# -eq 0 ]; then set -- rust packages macos ios; fi

work=$(mktemp -d /tmp/ldm-test.XXXX)
server=""
simulators=()
cleanup() {
    if [ -n "$server" ]; then kill "$server" 2>/dev/null || true; fi
    LDM_STATE_DIR=$work/state "$programs/ldm" stop >/dev/null 2>&1 || true
    for simulator in ${simulators[@]+"${simulators[@]}"}; do xcrun simctl delete "$simulator" || true; done
    rm -rf "$work"
}
trap cleanup EXIT

start_server() {
    if [ -n "$server" ]; then return; fi
    "$programs/ldm-testserver" --port 0 >"$work/server.log" &
    server=$!
    until address=$(sed -n 's/^Index: \(.*\)\/$/\1/p' "$work/server.log") && [ -n "$address" ]; do sleep 0.1; done
    export TEST_RUNNER_LDM_TEST_SERVER=$address
}

# Arguments: name, scheme, destination.
ui_test() {
    local results=build/results/$1.xcresult status=0
    rm -rf "$results" "build/screenshots/$1"
    mkdir -p build/results build/screenshots
    xcodebuild test -project LibreDownloadManager.xcodeproj -scheme "$2" -destination "$3" \
        -derivedDataPath build/derived -resultBundlePath "$results" || status=$?
    xcrun xcresulttool export attachments --path "$results" --output-path "build/screenshots/$1" || true
    return $status
}

test_rust() {
    (cd "$root" && cargo test --locked -p ldm-types -p ldm-engine -p ldm-ipc -p ldmd -p ldm-cli \
        -p ldm-native-host -p ldm-ffi)
}

test_packages() {
    LDM_TEST_PROGRAMS=$programs swift test --package-path LdmKit
    LDM_TEST_PROGRAMS=$programs swift test --package-path LdmPhone
}

test_mac() {
    start_server
    export LDM_STATE_DIR=$work/state
    # Nothing goes to the real download folder, for which the system would ask the user.
    LDM_DAEMON=$PWD/build/programs/ldmd "$programs/ldm" settings download-dir "$work/Downloads"
    "$programs/ldm" stop
    # Shows what the app is busy with, should a test wait for it in vain.
    (sleep 60 && sample "Libre Download Manager" 3 -file "$PWD/build/results/sample.txt" >/dev/null 2>&1) &
    TEST_RUNNER_LDM_TEST_STATE=$LDM_STATE_DIR ui_test macos macOS "platform=macOS"
}

# Prints the device type and the runtime of an installed simulator with the newest iOS.
newest() {
    xcrun simctl list devices available --json | python3 -c '
import json, re, sys
version = lambda runtime: [int(part) for part in re.findall(r"\d+", runtime)]
devices = json.load(sys.stdin)["devices"]
for runtime in sorted((name for name in devices if ".iOS-" in name), key=version, reverse=True):
    for device in devices[runtime]:
        if device["name"].startswith(sys.argv[1]):
            print(device["deviceTypeIdentifier"], runtime)
            sys.exit()
sys.exit("no simulator for " + sys.argv[1])
' "$1"
}

test_phone() {
    start_server
    local kind type runtime simulator
    for kind in iPhone iPad; do
        read -r type runtime < <(newest "$kind")
        simulator=$(xcrun simctl create "ldm-test-$kind" "$type" "$runtime")
        simulators+=("$simulator")
        ui_test "$kind" iOS "platform=iOS Simulator,id=$simulator"
    done
}

(cd "$root" && cargo build --locked -p ldmd -p ldm-cli -p ldm-native-host -p ldm-testserver)
scripts/generate.sh
for part in "$@"; do
    case $part in
        rust) test_rust ;;
        packages) test_packages ;;
        macos) test_mac ;;
        ios) test_phone ;;
        *)
            echo "usage: $0 [rust] [packages] [macos] [ios]" >&2
            exit 2
            ;;
    esac
done
