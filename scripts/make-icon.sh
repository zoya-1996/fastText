#!/bin/sh
# Regenerates the app icon from scripts/make-icon.swift: resources/AppIcon.icns
# for macOS and resources/AppIcon.ico for Windows (put into the exe by build.rs).
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

swift "$root/scripts/make-icon.swift" "$work/icon.png"

iconset="$work/AppIcon.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$work/icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$work/icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done

iconutil --convert icns --output "$root/resources/AppIcon.icns" "$iconset"
echo "resources/AppIcon.icns"

# The icon at the top of README.md.
sips -z 256 256 "$work/icon.png" --out "$root/docs/images/icon.png" >/dev/null
echo "docs/images/icon.png"

swift "$root/scripts/make-icon.swift" --windows "$root/resources/AppIcon.ico"
echo "resources/AppIcon.ico"
