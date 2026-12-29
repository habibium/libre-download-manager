#!/bin/sh
# build.sh ABI API NDK CACHE OUT: makes the programs for videos, as libraries that Android unpacks with the app.
#
# Everything comes from its original place and has to match its hash. What is not built here from its source is the
# Python of python.org, and that of Chaquopy for 32-bit ARM, which python.org does not build for.
set -eu

abi=$1 api=$2 ndk=$3 cache=$4 out=$5
here=$(cd "$(dirname "$0")" && pwd)
jobs=${CARGO_BUILD_JOBS:-$(getconf _NPROCESSORS_ONLN)}

yt_dlp=2026.12.12
ffmpeg=9.1
lame=3.100
quickjs=0.19.0
python=3.14.11
python_arm=3.11.17-0

case $abi in
    arm64-v8a) target=aarch64-linux-android arch=aarch64 ;;
    armeabi-v7a) target=armv7a-linux-androideabi arch=arm ;;
    # Only emulators and few others, which are fast enough without what would need another assembler.
    x86_64) target=x86_64-linux-android arch=x86_64 more=--disable-x86asm ;;
    *) echo "There are no programs for $abi" >&2; exit 1 ;;
esac

# hash address [name]: prints where the file is.
fetch() {
    file=$cache/${3:-${2##*/}}
    # Some versions report a missing file on standard output, although they should not.
    if ! echo "$1  $file" | sha256sum -c --status > /dev/null 2>&1; then
        mkdir -p "$cache"
        curl --fail --silent --show-error --location --retry 3 --output "$file.$$" "$2" >&2
        echo "$1  $file.$$" | sha256sum -c --status > /dev/null || { echo "$2 is not the file it was" >&2; rm "$file.$$"; exit 1; }
        mv "$file.$$" "$file"
    fi
    echo "$file"
}
failed() {
    tail -n 30 "$1" >&2
    exit 1
}
command -v sha256sum > /dev/null || sha256sum() { shasum -a 256 "$@"; }

for folder in "$ndk"/toolchains/llvm/prebuilt/*/bin; do tools=$folder; done
# By name only, so that no path of this computer gets into the programs.
PATH=$tools:$PATH
export PATH
cc=$target$api-clang
flags="-O2 -fPIC -ffunction-sections -fdata-sections -fstack-protector-strong -D_FORTIFY_SOURCE=2"
# Devices with pages of 16 KB want this of 64-bit programs.
link="-Wl,--gc-sections -Wl,-z,relro,-z,now -Wl,-z,max-page-size=16384 -Wl,--build-id=none"

rm -rf "$out"
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
# Links programs that find their libraries next to them, whatever the environment says.
cat > near << END
#!/bin/sh
exec $cc "\$@" -Wl,--enable-new-dtags -Wl,-rpath,'\$ORIGIN'
END
chmod +x near
PATH=$work:$PATH

# Python

if [ $arch = arm ]; then
    base=https://repo1.maven.org/maven2/com/chaquo/python/target/$python_arm/target-$python_arm
    unzip -q "$(fetch 7516b90fcb8a5a2df70e5f9899aab7e63fa43efa0455c3ba7b846ae54d70ee2c $base-$abi.zip)" -d python
    unzip -q "$(fetch 860d5684cfb30cb4b7ff71dd3ba3f9b352e7a91a7329552e1be7ca87a4ae4cf5 $base-stdlib.zip)" -d stdlib
    include=python/include libraries=python/jniLibs/$abi modules=python/lib-dynload/$abi version=3.11
    # This one does not carry its name, so Android would not find it for the modules, although it is there already.
    mv $libraries/libpython$version.so $libraries/libpython_real.so
    near -shared -nostdlib -Wl,-soname,libpython$version.so -Wl,--no-as-needed -L$libraries -lpython_real \
        -o $libraries/libpython$version.so
    cp $libraries/libpython_real.so "$out"
    more_python=-lpython_real
else
    if [ $arch = aarch64 ]; then
        hash=7d4ee7897a964d7045a4f0938d19491583a5e747165d69ad25dfa038189e8ab4
    else
        hash=01b813a6500a0408a5294883dec293ccd8aff1c8a906e4701aa097176c4b0cd0
    fi
    mkdir python
    tar -xzf "$(fetch $hash https://www.python.org/ftp/python/$python/python-$python-$arch-linux-android.tar.gz)" -C python
    version=${python%.*}
    include=python/prefix/include libraries=python/prefix/lib
    mv python/prefix/lib/python$version stdlib
    modules=stdlib/lib-dynload
fi
cp $libraries/libpython$version.so $libraries/libssl_python.so $libraries/libcrypto_python.so "$out"
# With OpenSSL, because the module for it does not know where to look.
near $flags $link -I$include/python$version "$here/python.c" -L$libraries -Wl,--no-as-needed -lpython$version \
    ${more_python:-} -lssl_python -lcrypto_python -Wl,--as-needed -o "$out/libpython.so"

for module in $modules/*.so; do
    name=${module##*/}
    name=${name%%.*}
    case $name in
        # Tests, debugging, and what nobody uses here.
        _test* | _ctypes_test | xx* | _xx* | _sqlite3 | _zstd | _interp* | _lsprof | _remote_debugging | syslog) ;;
        *) cp "$module" "$out/libpy_$name.so" ;;
    esac
done

# zlib is a module as well, so what comes before it must not be compressed.
pack_stdlib() (
    cp "$here/sitecustomize.py" "$here/_android_support.py" stdlib
    cp -r licenses stdlib
    cd stdlib
    rm -rf test idlelib tkinter turtledemo ensurepip venv pydoc_data lib-dynload config-* lib2to3 distutils curses \
        _pyrepl unittest sqlite3 dbm msilib turtle.py site-packages
    find . -name __pycache__ -prune -exec rm -rf {} +
    find . -exec touch -t 200001010000 {} +
    first="encodings/__init__.py encodings/aliases.py encodings/utf_8.py encodings/ascii.py encodings/latin_1.py
        _android_support.py sitecustomize.py"
    zip -q -X -0 "$out/libstdlib.zip" $first
    rm $first
    find . -type f \( -name '*.py' -o -path './licenses/*' \) | sed 's|^\./||' | LC_ALL=C sort |
        zip -q -X -9 "$out/libstdlib.zip" -@
    mv "$out/libstdlib.zip" "$out/libstdlib.so"
)
mkdir licenses

# yt-dlp

cp "$(fetch 64dc23fcd1838b1c085d20b4e60c63add7d8847f93348f58f28dc91ddf9a07cf \
    https://github.com/yt-dlp/yt-dlp/releases/download/$yt_dlp/yt-dlp yt-dlp-$yt_dlp)" "$out/libytdlp.so"

# QuickJS-ng

tar -xzf "$(fetch 99e20b45dc75293abad3a795957de1a5302e16bdbc707c93550aaf20c9891baf \
    https://github.com/quickjs-ng/quickjs/archive/refs/tags/v$quickjs.tar.gz quickjs-$quickjs.tar.gz)"
(
    cd quickjs-$quickjs
    $cc $flags $link -std=gnu11 -DNDEBUG -D_GNU_SOURCE -DQUICKJS_NG_BUILD -DQJS_BUILD_LIBC -w -I. \
        qjs.c quickjs.c quickjs-libc.c libregexp.c libunicode.c dtoa.c gen/repl.c gen/standalone.c \
        -lm -ldl -o "$out/libqjs.so"
)

# LAME

tar -xzf "$(fetch ddfe36cab873794038ae2c1210557ad34857a4b6bdc515785d1da9e175b1da1e \
    https://downloads.sourceforge.net/project/lame/lame/$lame/lame-$lame.tar.gz)"
(
    cd lame-$lame
    ./configure --host=${target%android*}android --prefix="$work/lame" --disable-shared --enable-static --disable-frontend \
        --disable-decoder --disable-gtktest --disable-analyzer-hooks CC=$cc AR=llvm-ar RANLIB=llvm-ranlib \
        CFLAGS="$flags -DNDEBUG -w" > ../lame.log 2>&1 || failed ../lame.log
    make -j"$jobs" install >> ../lame.log 2>&1 || failed ../lame.log
)

# FFmpeg: joins picture and sound, converts sound and subtitles, and records live streams. It never sees more than that,
# so there are no decoders for pictures. It shares OpenSSL with Python.

tar -xJf "$(fetch 1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433 \
    https://ffmpeg.org/releases/ffmpeg-$ffmpeg.tar.xz)"
mkdir tls
cp -r $include/openssl tls
cp $libraries/libssl_python.so $libraries/libcrypto_python.so tls
sound=aac,aac_latm,ac3,eac3,alac,flac,mp3,mp2,opus,vorbis,wavpack,wmav1,wmav2,pcm_s16le,pcm_s16be,pcm_s24le,pcm_f32le,pcm_u8,pcm_mulaw,pcm_alaw
subtitles=ass,ssa,subrip,srt,webvtt,movtext
containers=mov,matroska,webm_dash_manifest,mpegts,mpegps,flv,live_flv,hls,aac,ac3,eac3,mp3,ogg,flac,wav,asf,avi,h264,hevc,webvtt,srt,ass,ffmetadata,concat,data
(
    cd ffmpeg-$ffmpeg
    # Not found by itself, because the libraries have another name.
    sed -i.old 's/-lssl -lcrypto/-lssl_python -lcrypto_python/' configure
    ./configure --target-os=android --arch=$arch --enable-cross-compile --cross-prefix=llvm- --cc=$cc --ld=near \
        --host-cc="${HOST_CC:-cc}" --pkg-config=false --prefix=/usr --extra-version=ldm \
        --extra-cflags="$flags -I../tls -I../lame/include" --extra-ldflags="$link -L../tls -L../lame/lib" \
        ${more:-} --enable-pic --enable-small --disable-debug --disable-doc --disable-autodetect --disable-everything \
        --disable-avdevice --disable-ffplay --disable-ffprobe --enable-version3 --enable-openssl --enable-libmp3lame \
        --enable-protocol=file,pipe,http,https,httpproxy,tcp,tls,crypto,data,hls,rtmp,rtmps,rtmpt,concat \
        --enable-demuxer=$containers --enable-parser=aac,aac_latm,ac3,av1,flac,h264,hevc,mpegaudio,opus,vorbis,vp8,vp9,mpeg4video,mpegvideo \
        --enable-muxer=mp4,mov,ipod,matroska,matroska_audio,webm,mp3,adts,ogg,opus,oga,flac,wav,mpegts,flv,webvtt,srt,ass,null,ffmetadata \
        --enable-decoder=$sound,$subtitles --enable-encoder=libmp3lame,movtext,subrip,srt,webvtt,ass,ssa,pcm_s16le,wrapped_avframe \
        --enable-bsf=aac_adtstoasc,av1_frame_merge,av1_metadata,extract_extradata,h264_mp4toannexb,hevc_mp4toannexb,h264_metadata,hevc_metadata,null,setts,vp9_superframe,vp9_superframe_split,opus_metadata \
        --enable-filter=aresample,aformat,anull,null,abuffer,abuffersink,atrim,volume \
        > ../ffmpeg.log 2>&1 || failed ffbuild/config.log
    make -j"$jobs" ffmpeg >> ../ffmpeg.log 2>&1 || failed ../ffmpeg.log
    cp ffmpeg "$out/libffmpeg.so"
)

# Their licences ask for these texts to come along.
cp "$here"/licenses/*.txt licenses
cp quickjs-$quickjs/LICENSE licenses/quickjs.txt
cp lame-$lame/COPYING licenses/lame.txt
cp ffmpeg-$ffmpeg/COPYING.LGPLv3 ffmpeg-$ffmpeg/COPYING.GPLv3 licenses
pack_stdlib

for library in "$out"/*.so; do
    case ${library##*/} in
        libstdlib.so | libytdlp.so) ;;
        *) llvm-strip --strip-unneeded "$library" ;;
    esac
done
