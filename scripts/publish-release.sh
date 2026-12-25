#!/bin/sh
# Creates the GitHub release of a tag with these files, or adds them to it. A file of the same name is replaced.
# The text comes from CHANGELOG.md and packaging/downloads.md.
# Usage: publish-release.sh v1.2.3 FILE...      Needs gh.
set -eu

fail() {
    echo "$0: $*" >&2
    exit 1
}

[ $# -ge 2 ] || fail "usage: publish-release.sh v1.2.3 FILE..."
tag=$1 version=${1#v}
shift
for file in "$@"; do
    [ -f "$file" ] || fail "$file is missing"
    case ${file##*/} in *"$version"*) ;; *) fail "$file is not from version $version" ;; esac
done

temp=$(mktemp -d)
trap 'rm -rf "$temp"' EXIT

git show "$tag:Cargo.toml" | grep -qxF "version = \"$version\"" || fail "Cargo.toml has another version than $tag"
git show "$tag:CHANGELOG.md" |
    awk -v heading="## $version " '/^## / { inside = index($0, heading) == 1; next } inside' >"$temp/notes.md"
grep -q . "$temp/notes.md" || fail "CHANGELOG.md says nothing about $version"
git show "$tag:packaging/downloads.md" >>"$temp/notes.md"

if ! gh release view "$tag" >/dev/null 2>&1; then
    case $version in *-*) set -- "$@" --prerelease ;; esac
    # Nobody sees it before everything is there.
    gh release create "$tag" --verify-tag --draft --title "$version" --notes-file "$temp/notes.md" "$@"
else
    gh release upload "$tag" --clobber "$@"
fi

# Over all files, also those of an earlier run.
mkdir "$temp/files"
gh release download "$tag" --dir "$temp/files"
rm -f "$temp/files/SHA256SUMS"
(cd "$temp/files" && sha256sum -- * >"$temp/SHA256SUMS")
gh release upload "$tag" --clobber "$temp/SHA256SUMS"
gh release edit "$tag" --draft=false --notes-file "$temp/notes.md"
