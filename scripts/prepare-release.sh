#!/bin/sh
# Writes a new version into all files that name it, and what has changed into CHANGELOG.md.
# Usage: prepare-release.sh 1.2.3 | 1.2.3-beta.4        Needs git-cliff and Node.js. docs/releasing.md has the next steps.
set -eu
cd "$(dirname "$0")/.."

version=${1:-}
if ! echo "$version" | grep -qxE '[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?'; then
    echo "usage: $0 1.2.3 | 1.2.3-beta.4" >&2
    exit 2
fi
if git rev-parse -q --verify "refs/tags/v$version" >/dev/null; then
    echo "$0: v$version exists already" >&2
    exit 1
fi

# Every package has to bring the licenses of its libraries along.
node scripts/licenses.mjs --check

sed -i "/^\[workspace.package\]/,/^\[/s/^version = .*/version = \"$version\"/" Cargo.toml
for manifest in Cargo.toml crates/ldm-torrent/interop/Cargo.toml crates/ldm-torrent/fuzz/Cargo.toml; do
    cargo update --quiet --workspace --offline --manifest-path "$manifest"
done

# Browsers only take numbers.
sed -i "s/^  \"version\": .*/  \"version\": \"${version%%-*}\",/" extension/manifest.json

# AppStream sorts what follows a ~ before the final version.
case $version in
    *-*) release="version=\"$(echo "$version" | tr - '~')\" type=\"development\"" ;;
    *) release="version=\"$version\"" ;;
esac
sed -i "s|^  <releases>|&\n    <release $release date=\"$(date +%F)\"/>|" apps/linux/data/*.metainfo.xml

set -- --tag "v$version" --offline
case $version in
    *-*) set -- "$@" --unreleased ;;
    *)
        # What is new since the last final version, not since the last beta.
        last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude '*-*' 2>/dev/null ||
            git rev-list --max-parents=0 HEAD)
        set -- "$@" --ignore-tags - "$last.."
        ;;
esac
if [ -f CHANGELOG.md ]; then
    git-cliff "$@" --prepend CHANGELOG.md
else
    git-cliff "$@" --output CHANGELOG.md
fi
git status --short
