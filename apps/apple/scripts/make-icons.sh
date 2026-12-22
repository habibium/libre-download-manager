#!/bin/sh
# Draws the app icons from the icon of the Linux app. Needs rsvg-convert (librsvg).
set -eu
cd "$(dirname "$0")/.."

source=../linux/data/icons/hicolor/scalable/apps/io.github.habibium.LibreDownloadManager.svg
symbol=$(grep '<path' "$source")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Arguments: file name, background, transformation of the symbol, colour filter.
draw() {
    cat >"$work/$1.svg" <<SVG
<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">
  <linearGradient id="plate" x1="0" x2="0" y1="0" y2="1">
    <stop stop-color="#2b7038"/>
    <stop offset="1" stop-color="#144220"/>
  </linearGradient>
  <filter id="shadow" x="-10%" y="-10%" width="120%" height="125%">
    <feDropShadow dx="0" dy="10" stdDeviation="10" flood-opacity=".3"/>
  </filter>
  <filter id="grey"><feColorMatrix type="saturate" values="0"/></filter>
  $2
  <g transform="$3" $4>$symbol</g>
</svg>
SVG
}

# On the Mac, icons bring their own shape and margin: 824 of 1024 points.
draw mac '<rect width="824" height="824" x="100" y="100" rx="185" fill="url(#plate)" filter="url(#shadow)"/>' \
    'translate(512 512) scale(7.92) translate(-64 -60)' ''
# iOS cuts the shape out of a full square.
draw ios '<rect width="1024" height="1024" fill="url(#plate)"/>' \
    'translate(512 512) scale(9.2) translate(-64 -60)' ''
# Dark: the system draws the background. Tinted: it uses only the brightness.
draw ios-dark '' 'translate(512 512) scale(9.2) translate(-64 -60)' ''
draw ios-tinted '<rect width="1024" height="1024"/>' 'translate(512 512) scale(9.2) translate(-64 -60)' 'filter="url(#grey)"'

mac=macOS/Assets.xcassets/AppIcon.appiconset
images=
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        pixels=$((size * scale))
        rsvg-convert -w $pixels -h $pixels "$work/mac.svg" -o "$mac/icon-$pixels.png"
        images="$images${images:+,}
    { \"idiom\": \"mac\", \"size\": \"${size}x$size\", \"scale\": \"${scale}x\", \"filename\": \"icon-$pixels.png\" }"
    done
done
printf '{\n  "images": [%s\n  ],\n  "info": { "author": "xcode", "version": 1 }\n}\n' "$images" >"$mac/Contents.json"

ios=iOS/Assets.xcassets/AppIcon.appiconset
for variant in ios ios-dark ios-tinted; do
    rsvg-convert -w 1024 -h 1024 "$work/$variant.svg" -o "$ios/$variant.png"
done
cat >"$ios/Contents.json" <<'JSON'
{
  "images": [
    { "idiom": "universal", "platform": "ios", "size": "1024x1024", "filename": "ios.png" },
    {
      "appearances": [{ "appearance": "luminosity", "value": "dark" }],
      "idiom": "universal", "platform": "ios", "size": "1024x1024", "filename": "ios-dark.png"
    },
    {
      "appearances": [{ "appearance": "luminosity", "value": "tinted" }],
      "idiom": "universal", "platform": "ios", "size": "1024x1024", "filename": "ios-tinted.png"
    }
  ],
  "info": { "author": "xcode", "version": 1 }
}
JSON
