#!/bin/sh
# Builds the Windows app on Linux, against the real Windows App SDK.
#
# Usage: linux/build.sh [build|publish] [x64|arm64] [ARGUMENTS OF DOTNET...]
#
# 'build' compiles the XAML and all code, as a check. 'publish' makes the same app as build.ps1, in
# artifacts/<architecture>.
#
# Needs Wine with its Mono (tested with Wine 11.23, Mono 11.3), the .NET SDK and lld-link. To publish,
# also the libraries that 'cargo xwin cache xwin' fetches to XWIN_CACHE_DIR. DOTNET, WINE and LLD_LINK
# name other commands than 'dotnet', 'wine' and 'lld-link'. Everything else goes to LDM_WINDOWS_CACHE,
# by default ~/.cache/ldm-windows-build.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
app=$(dirname "$here")
dotnet=${DOTNET:-dotnet}
caches=${XDG_CACHE_HOME:-$HOME/.cache}
export LDM_WINDOWS_CACHE="${LDM_WINDOWS_CACHE:-$caches/ldm-windows-build}"
project=$app/src/LibreDownloadManager

fail() {
    echo "build.sh: $1" >&2
    exit 1
}

linker=$(command -v "${LLD_LINK:-lld-link}") || fail "lld-link is missing; it is part of LLD"
command=${1:-build}
[ $# -eq 0 ] || shift
architecture=x64
case ${1:-} in
    x64 | arm64)
        architecture=$1
        shift
        ;;
esac

# global.json only counts from its own folder on.
cd "$app"
$dotnet restore "$project" -p:EnableWindowsTargeting=true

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

indexer=$LDM_WINDOWS_CACHE/makepri
if [ ! -f "$indexer/source" ] || [ "$here/shpath.def" -nt "$indexer/source" ] ||
    [ "$(cat "$indexer/source")" != "$sdk" ]; then
    rm -rf "$indexer"
    mkdir -p "$indexer"
    cp "$sdk/mrmsupport.dll" "$indexer"
    LC_ALL=C sed 's/SHCORE\.dll/shpath.dll/' "$sdk/makepri.exe" >"$indexer/makepri.exe"
    # An object file for x64 with nothing in it: the linker wants at least one.
    { printf '\144\206' && head -c 18 /dev/zero; } >"$indexer/empty.obj"
    "$linker" /dll /noentry /noimplib "/def:$here/shpath.def" "/out:$indexer/shpath.dll" "$indexer/empty.obj"
    echo "$sdk" >"$indexer/source"
fi

# MSBuild wants the path of a program, not a command.
wrap() {
    printf '#!/bin/sh\nexec "%s/wine.sh" "%s" "$@"\n' "$here" "$2" >"$LDM_WINDOWS_CACHE/$1"
    chmod +x "$LDM_WINDOWS_CACHE/$1"
}
wrap XamlCompiler.exe "$compiler/XamlCompiler.exe"
wrap mt.exe "$sdk/mt.exe"
wrap makepri.exe "$indexer/makepri.exe"

run() {
    $dotnet "$command" "$project" --no-restore -r "win-$architecture" -p:EnableWindowsTargeting=true \
        "-p:XamlCompilerExePath=$LDM_WINDOWS_CACHE/XamlCompiler.exe" \
        "-p:ManifestTool=$LDM_WINDOWS_CACHE/mt.exe" \
        "-p:MakePriExeFullPath=$LDM_WINDOWS_CACHE/makepri.exe" -p:DisableSharedPriExpansionCache=true \
        "-p:CustomAfterMicrosoftCommonTargets=$here/build.targets" \
        "$@"
}

if [ "$command" != publish ]; then
    run "$@"
    exit
fi

libraries=${XWIN_CACHE_DIR:-$caches/cargo-xwin}/xwin
[ "$architecture" = x64 ] && machine=x86_64 || machine=aarch64
[ -f "$libraries/crt/lib/$machine/libcmt.lib" ] ||
    fail "no libraries for $architecture in $libraries; fetch them with XWIN_ARCH=x86_64,aarch64 cargo xwin cache xwin"
export LIB="$libraries/crt/lib/$machine;$libraries/sdk/lib/ucrt/$machine;$libraries/sdk/lib/um/$machine"

output=$app/artifacts/$architecture
rm -rf "$output" "$output-symbols"
# IlcUseEnvironmentalTools: do not look for Visual Studio. lld-link knows no source links, which would
# only be in the symbols.
run -c Release -o "$output" -p:DisableUnsupportedError=true \
    -p:IlcUseEnvironmentalTools=true -p:EnableSourceLink=false "-p:CppLinker=$linker" "$@"

# Kept for crash reports, but nothing the user needs.
mkdir -p "$output-symbols"
find "$output" -name '*.pdb' -exec mv -t "$output-symbols" {} +

# Without the resource index and what it points to, the app stops before it shows a window.
for file in LibreDownloadManager.exe LibreDownloadManager.pri Microsoft.ui.xaml.dll Assets/AppIcon.ico; do
    [ -f "$output/$file" ] || fail "$file is missing in the published app"
done
echo "Published to $output ($(du -sh "$output" | cut -f1))"
