#!/bin/sh
# Renders the screenshots of the website with the app's own offscreen
# snapshot tool, in the light and the dark theme, and writes them as WebP
# into site/public/shots: each at the window's size in points (`-1x`) and
# at twice that (`-2x`); and the startup animation as videos, into
# site/public/videos. The window sizes here must match the `points`
# given to <Shot> in app/page.tsx.
#
# Run from anywhere: sh site/scripts/make-shots.sh
# Needs cwebp and ffmpeg (brew install webp ffmpeg). Extra arguments for
# cargo, such as a mirror, go in CARGO_ARGS, as with scripts/bundle-macos.sh.
set -eu

repo=$(cd "$(dirname "$0")/../.." && pwd)
site="$repo/site"
# The real path: /var is a link to /private/var, and a home folder given
# through the link would not be recognised in the document's real path.
work=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "$work"' EXIT

# The title bar shows the document's folder relative to the home folder:
# a home of our own makes it read "~/笔记" instead of where the repo is.
mkdir -p "$work/home" "$work/png"
cp -R "$site/demo/笔记" "$work/home/笔记"
notes="$work/home/笔记"

cd "$repo"
# shellcheck disable=SC2086
cargo ${CARGO_ARGS:-} build --features snapshot --example snapshot
snapshot="$repo/target/debug/examples/snapshot"

# shot NAME WIDTHxHEIGHT DOCUMENT FLAGS...
shot() {
    name=$1
    size=$2
    shift 2
    for theme in light dark; do
        dark=""
        [ "$theme" = dark ] && dark="--dark"
        HOME="$work/home" "$snapshot" "$@" "$work/png/$name-$theme.png" \
            --size "$size" $dark >/dev/null
        echo "${size%x*}" >"$work/png/$name-$theme.points"
    done
}

# The hero is a full-size window; the rest are smaller windows, so that
# their text stays readable at the size the page shows them.
shot typesetting 1280x800 "$notes/京都五日.md" --sidebar files --of-folder
small=1024x640
shot editing $small "$notes/京都五日.md" --sidebar outline --edit "十一月的京都"
shot table $small "$notes/京都五日.md" --sidebar none --edit "竹林小径" --table-menu row
shot feishu $small "$notes/发布说明.md" --sidebar none --feishu-pushed --feishu-menu
shot picture $small "$notes/发布说明.md" --sidebar none --pick-picture

# The looks: a picture behind the page, the startup animation playing that
# picture, and the startup animation as it comes (the sky), each caught
# halfway through. The picture is site/demo/wallpaper.jpg: put another
# there to show another.
wallpaper="$site/demo/wallpaper.jpg"
shot wallpaper 1280x800 "$notes/京都五日.md" --sidebar files --of-folder \
    --block-image "$wallpaper" --picture-strength 0.6
shot startup 1280x800 "$notes/京都五日.md" --sidebar files --of-folder \
    --startup 2000 --startup-image "$wallpaper" --startup-seconds 4
shot sky 1280x800 "$notes/京都五日.md" --sidebar files --of-folder \
    --startup 1700 --startup-seconds 4

rm -f "$site/public/shots/"*.webp
for png in "$work/png"/*.png; do
    name=$(basename "$png" .png)
    points=$(cat "$work/png/$name.points")
    cwebp -quiet -q 86 "$png" -o "$site/public/shots/$name-2x.webp"
    cwebp -quiet -q 86 -resize "$points" 0 "$png" -o "$site/public/shots/$name-1x.webp"
done
echo "screenshots written to $site/public/shots"

# The startup animation moves, so it is also a video: every frame drawn by
# the app (`--startup-frames`), made into H.264 by ffmpeg, with the frame
# at POSTER (a frame number, 30 a second) as the picture shown before it
# plays. These are the clips of the same names in lib/videos.ts.
# clip NAME POSTER FLAGS...
clip() {
    name=$1
    poster=$2
    shift 2
    for theme in light dark; do
        dark=""
        [ "$theme" = dark ] && dark="--dark"
        frames="$work/frames/$name-$theme"
        HOME="$work/home" "$snapshot" "$@" "$work/unused.png" \
            --size 1280x800 $dark --startup-frames "$frames" --fps 30 >/dev/null
        ffmpeg -loglevel error -y -framerate 30 -i "$frames/%04d.bmp" -an \
            -vf "scale=1600:-2,format=yuv420p" -c:v libx264 -crf 22 -preset slow \
            -movflags +faststart "$site/public/videos/$name-$theme.mp4"
        # Homebrew's ffmpeg has no WebP encoder: a PNG first, then cwebp.
        ffmpeg -loglevel error -y -i "$frames/$poster.bmp" "$work/poster.png"
        cwebp -quiet -q 86 -resize 1600 0 "$work/poster.png" \
            -o "$site/public/videos/$name-$theme.webp"
    done
}

mkdir -p "$site/public/videos"
clip startup 0060 "$notes/京都五日.md" --sidebar files --of-folder \
    --startup-image "$wallpaper" --startup-seconds 4
clip sky 0051 "$notes/京都五日.md" --sidebar files --of-folder --startup-seconds 4
echo "videos written to $site/public/videos"
