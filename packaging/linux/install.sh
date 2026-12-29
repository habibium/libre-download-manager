#!/bin/sh
# Installs Libre Download Manager for you alone, without root. A newer version replaces an older one, and
# running downloads continue with it.
# Usage: ./install.sh [uninstall]        PREFIX=/another/folder ./install.sh
set -eu
cd "$(dirname "$0")"

prefix=${PREFIX:-$HOME/.local}
case $prefix in
    /*) ;;
    *)
        echo "$0: PREFIX has to start with /" >&2
        exit 2
        ;;
esac
ldm=$prefix/bin/ldm
share=$prefix/share
own=$share/libre-download-manager

# A program in a desktop entry, where a path with a space or another unusual character needs quotes.
quoted() {
    case $1 in
        *[!A-Za-z0-9/._+-]*) printf '"%s"' "$(printf %s "$1" | sed 's/\\/\\\\\\\\/g; s/["`$]/\\\\&/g; s/%/%%/g')" ;;
        *) printf %s "$1" ;;
    esac
}

refresh_caches() {
    # Only caches that exist: without one, desktops read the directories themselves.
    if [ -f "$share/icons/hicolor/icon-theme.cache" ]; then gtk-update-icon-cache -qtf "$share/icons/hicolor" || true; fi
    if [ -f "$share/applications/mimeinfo.cache" ]; then update-desktop-database -q "$share/applications" || true; fi
}

case ${1:-install} in
    install)
        find bin share -type f | while read -r file; do
            mode=644
            if [ -x "$file" ]; then mode=755; fi
            install -Dm"$mode" "$file" "$prefix/$file"
        done
        # With the full path, because a desktop's search path often lacks ~/.local/bin.
        program=$(quoted "$prefix/bin/ldm-gtk" | sed 's/[\\&|]/\\&/g')
        sed -i "s|^Exec=[^ ]*|Exec=$program|" "$share"/applications/io.github.habibium.LibreDownloadManager.desktop

        if ! missing=$(ldd "$prefix/bin/ldm-gtk" 2>&1) || echo "$missing" | grep -q 'not found'; then
            echo "The app will not start, because this system lacks something it needs (libadwaita 1.8 or newer):" >&2
            echo "$missing" | grep 'not found' >&2 || true
            echo "The ldm command works without it." >&2
        fi
        # A running engine is still the old program; the new one continues its downloads.
        if "$ldm" stop | grep -q ^Stopped; then "$ldm" list >/dev/null; fi
        "$own/register-browsers.sh" register "$prefix/bin/ldm-native-host"
        refresh_caches

        echo
        echo "Installed. To take over downloads from the browser, load this folder as an extension:"
        echo "  $own/extension"
        case ":$PATH:" in
            *":$prefix/bin:"*) ;;
            *) echo "$prefix/bin is not in your PATH, so 'ldm' needs its full path." ;;
        esac
        ;;
    uninstall)
        if [ -x "$ldm" ]; then "$ldm" stop; fi
        share/libre-download-manager/register-browsers.sh unregister "$prefix/bin/ldm-native-host"
        find bin share -type f | while read -r file; do rm -f "$prefix/$file"; done
        rmdir "$own/extension/icons" "$own/extension" "$own/licenses" "$own" 2>/dev/null || true
        # Written by the engine when the user wants it to start at login.
        rm -f "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/io.github.habibium.LibreDownloadManager.Engine.desktop"
        refresh_caches
        echo "Uninstalled. Downloaded files, the list and the settings are still there."
        ;;
    *)
        echo "usage: $0 [uninstall]" >&2
        exit 2
        ;;
esac
