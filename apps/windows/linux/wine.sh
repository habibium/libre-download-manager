#!/bin/sh
# Usage: wine.sh PROGRAM [ARGUMENTS...]
# Runs a Windows build tool on Linux paths, in a Wine prefix and a home folder of its own.
set -eu
for argument; do
    shift
    # Windows programs take an argument that starts with a slash for an option. The build puts '//?/' in
    # front of some paths, as Windows wants it for long ones.
    case $argument in
        //[?]//*) argument=Z:${argument#//[?]/} ;;
        /*/*) argument=Z:$argument ;;
        -out:/*) argument=-out:Z:${argument#-out:} ;;
    esac
    set -- "$@" "$argument"
done

output=$(mktemp)
trap 'rm -f "$output"' EXIT
export HOME="$LDM_WINDOWS_CACHE/home" WINEPREFIX="$LDM_WINDOWS_CACHE/prefix" WINEDEBUG=-all
export WINEDLLOVERRIDES="winemenubuilder.exe=d"
unset DISPLAY WAYLAND_DISPLAY
mkdir -p "$HOME"

# The background processes of Wine inherit the output. MSBuild would wait for them if it was a pipe.
status=0
"${WINE:-wine}" "$@" >"$output" 2>&1 </dev/null || status=$?
cat "$output"
exit $status
