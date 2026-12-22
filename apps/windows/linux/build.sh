#!/bin/sh
# Compiles the Windows app on Linux: the XAML and all code against the real Windows App SDK.
# The result lacks its resource index and does not start. It is a check, not a build to ship.
#
# Usage: linux/build.sh [build|publish] [ARGUMENTS OF DOTNET...]
#
# Needs Wine with its Mono (tested with Wine 11.23, Mono 11.3) and the .NET SDK. DOTNET and WINE
# name other commands than 'dotnet' and 'wine'. Everything else goes to LDM_WINDOWS_CACHE, by
# default ~/.cache/ldm-windows-build.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
dotnet=${DOTNET:-dotnet}
export LDM_WINDOWS_CACHE="${LDM_WINDOWS_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/ldm-windows-build}"
project=$here/../src/LibreDownloadManager
command=${1:-build}
[ $# -eq 0 ] || shift

# Packing the resource index is left out: MakePri.exe needs a function that Wine lacks.
properties="-p:EnableWindowsTargeting=true -p:AppxGeneratePriEnabled=false"
$dotnet restore "$project" $properties

packages=$($dotnet nuget locals global-packages --list | sed 's/^global-packages: //')
newest() {
    # shellcheck disable=SC2012
    ls -d $1 | sort -V | tail -n 1
}
winui=$(newest "$packages/microsoft.windowsappsdk.winui/*/tools/net472")
runtime=$(newest "$packages/microsoft.netcore.app.runtime.win-x64/*/runtimes/win-x64/native")
sdk=$(newest "$packages/microsoft.windows.sdk.buildtools/*/bin/*/x64")

compiler=$LDM_WINDOWS_CACHE/xaml-compiler
if [ ! -f "$compiler/XamlCompiler.exe" ] || [ "$here/patch-xaml-compiler.cs" -nt "$compiler/XamlCompiler.exe" ] ||
    [ "$(cat "$compiler/source" 2>/dev/null)" != "$winui" ]; then
    rm -rf "$compiler"
    mkdir -p "$compiler"
    cp "$winui"/* "$compiler"
    $dotnet run "$here/patch-xaml-compiler.cs" -- "$winui/XamlCompiler.exe" "$compiler/XamlCompiler.exe"
    echo "$winui" >"$compiler/source"
fi
cp "$runtime/coreclr.dll" "$compiler"

# MSBuild wants the path of a program, not a command.
wrap() {
    printf '#!/bin/sh\nexec "%s/wine.sh" "%s" "$@"\n' "$here" "$2" >"$LDM_WINDOWS_CACHE/$1"
    chmod +x "$LDM_WINDOWS_CACHE/$1"
}
wrap XamlCompiler.exe "$compiler/XamlCompiler.exe"
wrap mt.exe "$sdk/mt.exe"

# shellcheck disable=SC2086
exec $dotnet "$command" "$project" --no-restore $properties \
    "-p:XamlCompilerExePath=$LDM_WINDOWS_CACHE/XamlCompiler.exe" \
    "-p:ManifestTool=$LDM_WINDOWS_CACHE/mt.exe" \
    "$@"
