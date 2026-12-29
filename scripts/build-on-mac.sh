#!/bin/bash
# Builds the disk image of the Mac app on another computer and fetches it: see docs/releasing.md.
# Usage: build-on-mac.sh HOST FOLDER REF JOBS DESTINATION
#
# FOLDER is on that Mac, a full path or below the home folder. If it has a file env.sh, that sets the
# PATH, for a Rust toolchain and XcodeGen that are not installed for everything else.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ $# -ne 5 ] || [ -z "$1" ]; then
    echo "usage: make dist-mac MAC=host [MAC_DIR=folder there] [MAC_JOBS=number] [REF=tag]" >&2
    exit 2
fi
host=$1 folder=$2 ref=$3 jobs=$4 destination=$5
case $jobs in *[!0-9]*) echo "MAC_JOBS is a number" >&2 && exit 2 ;; esac

# Runs the program on standard input there, with everything after the host as its arguments.
remote() {
    local words
    words=$(printf ' %q' "$@")
    ssh "$host" "bash -s --$words"
}

git rev-parse --verify --quiet "$ref^{commit}" >/dev/null || { echo "there is no $ref" >&2 && exit 2; }
echo "Sending $(git describe --always --tags "$ref") to $host"
remote "$folder" <<'REMOTE'
set -euo pipefail
mkdir -p "$1/source"
cd "$1/source"
if [ ! -f .ldm-build ] && [ -n "$(ls -A)" ]; then
    echo "$PWD holds something else, so choose another folder with MAC_DIR" >&2
    exit 1
fi
touch .ldm-build
# Everything but what cargo has compiled, so that no file of another version stays.
find . -mindepth 1 -maxdepth 1 ! -name target ! -name .ldm-build -exec rm -rf {} +
REMOTE
git archive --format=tar.gz "$ref" | ssh "$host" "tar -xzf - -C $(printf '%q' "$folder")/source"

remote "$folder" "$jobs" <<'REMOTE'
set -euo pipefail
cd "$1"
if [ -f env.sh ]; then . ./env.sh; else PATH=$PATH:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin; fi
if [ -n "$2" ]; then export LDM_JOBS=$2; fi
# Somebody may be working there.
nice source/apps/apple/scripts/build.sh macos </dev/null
REMOTE

mkdir -p "$destination"
scp -q "$host:$folder/source/apps/apple/build/dist/*.dmg" "$destination/"
ls -lh "$destination"/*.dmg
