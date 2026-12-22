#!/bin/sh
# Writes the Xcode project. Run build-rust.sh before, and this again whenever files come or go.
set -eu
cd "$(dirname "$0")/.."
# The app replaces an engine of another version, so both must have the same.
LDM_VERSION=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' ../../Cargo.toml)
export LDM_VERSION
exec xcodegen generate --quiet "$@"
