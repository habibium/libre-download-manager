#!/bin/sh
# Installs into a throwaway home directory, replaces the engine while it downloads, and checks
# that uninstalling leaves nothing but the user's data. A few small files stay in the
# directory printed at the end.
set -eu
cd "$(dirname "$0")/.."

make build
cargo build -q --release -p ldm-testserver

temp=$(mktemp -d)
export HOME="$temp/home" XDG_RUNTIME_DIR="$temp/run"
# Keeps notifications off the desktop of whoever runs this.
export DBUS_SESSION_BUS_ADDRESS=disabled:
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME LDM_STATE_DIR LDM_SOCKET LDM_DAEMON PREFIX DESTDIR
ldm=$HOME/.local/bin/ldm
server=

finish() {
    if [ -x "$ldm" ]; then "$ldm" stop >/dev/null || true; fi
    if [ -n "$server" ]; then kill "$server"; fi
    echo "Test files: $temp"
}
trap finish EXIT
trap 'exit 1' INT TERM

fail() {
    echo "FAIL  $*" >&2
    exit 1
}

run_make() {
    make "$@" CARGO=true >"$temp/make.log" 2>&1 || {
        cat "$temp/make.log"
        fail "make $*"
    }
}

engine_pid() {
    pgrep -u "$(id -u)" -f "^$HOME/.local/bin/ldmd" || true
}

mkdir -p "$HOME/.config/chromium" "$HOME/.config/mozilla" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

run_make install
for program in ldm ldmd ldm-gtk ldm-native-host; do
    [ -x "$HOME/.local/bin/$program" ] || fail "$program is missing"
done
[ ! -e "$HOME/.config/google-chrome" ] || fail "created a profile for a browser that is not there"
for manifest in .config/chromium/NativeMessagingHosts .mozilla/native-messaging-hosts; do
    grep -q "\"$HOME/.local/bin/ldm-native-host\"" "$HOME/$manifest"/*.json || fail "not registered in $manifest"
done
grep -q "^Exec=$HOME/.local/bin/ldm-gtk" "$HOME"/.local/share/applications/*.desktop || fail "wrong Exec line"
[ -f "$HOME/.local/share/libre-download-manager/extension/manifest.json" ] || fail "the extension is missing"
for file in bash-completion/completions/ldm zsh/site-functions/_ldm fish/vendor_completions.d/ldm.fish; do
    [ -f "$HOME/.local/share/$file" ] || fail "$file is missing"
done
for file in LICENSE LICENSE-EXCEPTION rust-libraries.txt; do
    [ -s "$HOME/.local/share/libre-download-manager/licenses/$file" ] || fail "$file is missing"
done
[ -z "$(engine_pid)" ] || fail "installing started an engine"
echo "ok    installs"

target/release/ldm-testserver --port 0 >"$temp/server.log" &
server=$!
sleep 0.3
site=$(sed -n 's|^Index: \(.*\)/$|\1|p' "$temp/server.log")
[ -n "$site" ] || fail "the test server did not start"
"$ldm" add "$site/small.bin" -f >/dev/null || fail "a small download failed"
"$ldm" add "$site/plain.bin" --limit 8M >/dev/null
sleep 1.5
old=$(engine_pid)
run_make install
new=$(engine_pid)
[ -n "$old" ] && [ -n "$new" ] && [ "$old" != "$new" ] || fail "the engine was not replaced ($old, $new)"
"$ldm" list | grep -q 'Downloading\|Connecting' || fail "the download did not continue: $("$ldm" list)"
"$ldm" limit 2 unlimited >/dev/null
"$ldm" follow 2 >/dev/null || fail "the download failed: $("$ldm" list)"
expected=$(target/release/ldm-testserver --sha256 /plain.bin | cut -d' ' -f1)
actual=$(sha256sum "$HOME/Downloads/plain.bin" | cut -d' ' -f1)
[ "$expected" = "$actual" ] || fail "the file is damaged"
"$ldm" remove 2 --delete-file >/dev/null
echo "ok    replaces a running engine"

run_make uninstall
[ -z "$(engine_pid)" ] || fail "the engine still runs"
left=$(cd "$HOME" && find . -type f | grep -v '^./.local/state/libre-download-manager/' || true)
[ "$left" = ./Downloads/small.bin ] || fail "wrong files are left: $left"
[ ! -e "$HOME/.local/share/libre-download-manager" ] || fail "an empty directory is left"
[ -d "$HOME/.local/state/libre-download-manager" ] || fail "the state is gone"
[ ! -e "$HOME/.mozilla" ] || fail "a directory for Firefox is left"
echo "ok    uninstalls"

run_make install DESTDIR="$temp/package" PREFIX=/usr
[ -x "$temp/package/usr/bin/ldmd" ] || fail "DESTDIR is ignored"
grep -q '^Exec=/usr/bin/ldm-gtk' "$temp"/package/usr/share/applications/*.desktop || fail "DESTDIR leaks into Exec"
[ ! -e "$HOME/.config/chromium/NativeMessagingHosts" ] || fail "packaging registered with the user's browser"
run_make uninstall DESTDIR="$temp/package" PREFIX=/usr
[ -z "$(find "$temp/package" -type f)" ] || fail "files are left in DESTDIR"
echo "ok    supports DESTDIR"

make dist CARGO=true >"$temp/make.log" 2>&1 || { cat "$temp/make.log"; fail "make dist"; }
version=$(target/release/ldm --version | cut -d' ' -f2)
mkdir "$temp/unpacked"
tar -xzf "target/dist/libre-download-manager-$version-linux-$(uname -m).tar.gz" -C "$temp/unpacked" --strip-components=1
rm -rf "$HOME/.local"
"$temp/unpacked/install.sh" >"$temp/package.log" 2>&1 || { cat "$temp/package.log"; fail "install.sh"; }
[ "$("$ldm" --version)" = "ldm $version" ] || fail "the package has another version"
grep -q "^Exec=$HOME/.local/bin/ldm-gtk %U" "$HOME"/.local/share/applications/*.desktop || fail "wrong Exec line in the package"
grep -q "\"$HOME/.local/bin/ldm-native-host\"" "$HOME"/.config/chromium/NativeMessagingHosts/*.json ||
    fail "the package does not register with browsers"
"$ldm" add "$site/plain.bin" --limit 8M >/dev/null
sleep 1.5
old=$(engine_pid)
"$temp/unpacked/install.sh" >"$temp/package.log" 2>&1 || { cat "$temp/package.log"; fail "install.sh for an upgrade"; }
new=$(engine_pid)
[ -n "$old" ] && [ -n "$new" ] && [ "$old" != "$new" ] || fail "the package did not replace the engine ($old, $new)"
"$ldm" list | grep -q 'Downloading\|Connecting' || fail "the download did not continue: $("$ldm" list)"
"$temp/unpacked/install.sh" uninstall >"$temp/package.log" 2>&1 || { cat "$temp/package.log"; fail "install.sh uninstall"; }
[ -z "$(engine_pid)" ] || fail "the engine still runs"
left=$(cd "$HOME" && find . -type f | grep -v '^./.local/state/libre-download-manager/\|^./Downloads/' || true)
[ -z "$left" ] || fail "the package leaves files: $left"
rm -f "$HOME"/Downloads/plain.bin*
echo "ok    installs, upgrades and uninstalls the package"

# Desktops would take what follows a space for an argument.
other="$temp/a folder & more"
PREFIX=$other "$temp/unpacked/install.sh" >"$temp/package.log" 2>&1 || { cat "$temp/package.log"; fail "install.sh into a folder"; }
entry=$(echo "$other"/share/applications/*.desktop)
grep -qxF "Exec=\"$other/bin/ldm-gtk\" %U" "$entry" || fail "wrong Exec line for a folder with spaces: $(grep ^Exec "$entry")"
if command -v desktop-file-validate >/dev/null; then desktop-file-validate "$entry" || fail "the entry is not valid"; fi
PREFIX=$other "$temp/unpacked/install.sh" uninstall >"$temp/package.log" 2>&1 || { cat "$temp/package.log"; fail "uninstalling from a folder"; }
[ -z "$(find "$other" -type f)" ] || fail "files are left in the folder"
echo "ok    installs into a folder with spaces"
