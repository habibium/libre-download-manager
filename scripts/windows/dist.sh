#!/bin/sh
# Builds the Windows installers on Linux: engine, app and package, into target/installer.
# docs/windows-installer.md lists what that needs.
#
# Usage: scripts/windows/dist.sh [x64] [arm64]
set -eu
cd "$(dirname "$0")/../.."
root=$PWD
[ $# -gt 0 ] || set -- x64 arm64

triple() {
    case $1 in
        x64) echo x86_64-pc-windows-msvc ;;
        arm64) echo aarch64-pc-windows-msvc ;;
        *) echo "dist.sh: unknown architecture $1" >&2 && return 1 ;;
    esac
}
targets=
for architecture; do
    target=$(triple "$architecture")
    targets="$targets --target $target"
done

# For ARM64, the crate ring calls clang with the options for clang-cl that cargo-xwin sets.
tools=$(mktemp -d)
trap 'rm -rf "$tools"' EXIT
clang=$(command -v clang) || { echo "dist.sh: clang is missing" >&2 && exit 1; }
cat >"$tools/clang" <<EOF
#!/bin/sh
for argument; do
    shift
    case \$argument in
        /imsvc) set -- "\$@" -isystem ;;
        -fuse-ld=*) ;;
        *) set -- "\$@" "\$argument" ;;
    esac
done
exec "$clang" "\$@"
EOF
chmod +x "$tools/clang"

# cargo-xwin links clang-cl to the clang in PATH and keeps that link, so it must not see the one above.
(
    # Replaces the flags in .cargo/config.toml. The paths of this computer stay out of the programs.
    export RUSTFLAGS="-C target-feature=+crt-static --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$root=."
    # shellcheck disable=SC2086
    environment=$(cargo xwin env $targets)
    eval "$environment"
    # shellcheck disable=SC2086
    PATH="$tools:$PATH" cargo build --release --locked $targets -p ldm-cli -p ldmd -p ldm-native-host
)

for architecture; do
    apps/windows/linux/build.sh publish "$architecture"
    node scripts/windows/package.mjs --arch "$architecture" --programs "target/$(triple "$architecture")/release"
done
