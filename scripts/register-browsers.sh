#!/bin/sh
# Tells the installed browsers where to find the native messaging host.
# Usage: register-browsers.sh register|unregister /absolute/path/to/ldm-native-host
set -eu

action=${1:-} host=${2:-}
case $action:$host in
    register:/* | unregister:/*) ;;
    *)
        echo "usage: $0 register|unregister /absolute/path/to/ldm-native-host" >&2
        exit 2
        ;;
esac

name=io.github.habibium.libre_download_manager
# Follows from "key" in the extension's manifest.json.
chromium_extension=ipjajhlephhomffpfadnlfekakjcjiab
firefox_extension=libre-download-manager@habibium.github.io
config=${XDG_CONFIG_HOME:-$HOME/.config}

manifest() {
    cat <<JSON
{
  "name": "$name",
  "description": "Hands downloads to Libre Download Manager",
  "path": "$host",
  "type": "stdio",
  $1
}
JSON
}

# Arguments: browser, its profile directory, the manifest directory in there, who may connect.
apply() {
    file=$2/$3/$name.json
    if [ "$action" = register ]; then
        # Browsers that were never used here stay untouched.
        [ -d "$2" ] || return 0
        mkdir -p "$2/$3"
        manifest "$4" >"$file"
        echo "Registered with $1"
    elif [ -f "$file" ] && grep -qF "\"$host\"" "$file"; then
        rm "$file"
        rmdir "$2/$3" 2>/dev/null || true
        echo "Unregistered from $1"
    fi
}

chromium() {
    apply "$1" "$config/$2" NativeMessagingHosts "\"allowed_origins\": [\"chrome-extension://$chromium_extension/\"]"
}

# Firefox reads ~/.mozilla/native-messaging-hosts even if it keeps its profiles in ~/.config/mozilla.
firefox() {
    if [ "$action" = register ] && [ -d "$config/mozilla" ]; then mkdir -p "$HOME/.mozilla"; fi
    apply Firefox "$HOME/.mozilla" native-messaging-hosts "\"allowed_extensions\": [\"$firefox_extension\"]"
    if [ "$action" = unregister ]; then rmdir "$HOME/.mozilla" 2>/dev/null || true; fi
}

chromium Chromium chromium
chromium "Google Chrome" google-chrome
chromium Brave BraveSoftware/Brave-Browser
chromium Vivaldi vivaldi
chromium "Microsoft Edge" microsoft-edge
firefox
