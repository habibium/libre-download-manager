#!/bin/sh
# Writes the Xcode project. Run build-rust.sh before, and this again whenever files come or go.
set -eu
cd "$(dirname "$0")/.."
# The app replaces an engine of another version, so both must have the same.
LDM_VERSION=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' ../../Cargo.toml)
if [ -d LdmPhone/Generated ]; then LDM_PHONE=YES; else LDM_PHONE=NO; fi
export LDM_VERSION LDM_PHONE
exec xcodegen generate --quiet "$@"
