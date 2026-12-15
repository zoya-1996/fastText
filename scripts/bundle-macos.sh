#!/bin/sh
# Builds dist/fastText.app.
#
#   scripts/bundle-macos.sh              # this machine's architecture
#   scripts/bundle-macos.sh --universal  # arm64 + x86_64 in one binary
#
# A universal build needs both Rust targets:
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
#
# CARGO_ARGS is passed to cargo before `build`, for example to fetch crates
# through a mirror:
#   CARGO_ARGS="--config $HOME/.cargo/mirror.toml" scripts/bundle-macos.sh
#
# What is bundled is taken from wherever cargo builds to, which is `target`
# unless CARGO_TARGET_DIR or cargo's configuration says otherwise.
#
# The app is signed ad hoc, which is enough to run it on the machine that
# built it. Distributing it needs a Developer ID signature and notarization.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

universal=false
for arg in "$@"; do
    case "$arg" in
        --universal) universal=true ;;
        *) echo "unknown option: $arg" >&2; exit 2 ;;
    esac
done

# The oldest macOS the app supports; see AGENTS.md.
export MACOSX_DEPLOYMENT_TARGET=15.0

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
app="dist/fastText.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

# Where cargo puts what it builds, asked of cargo itself. Taking `target` for
# granted would bundle whatever program was left there by an earlier build
# when this one went elsewhere: it would build, sign and run, as old code.
# shellcheck disable=SC2086
metadata=$(cargo ${CARGO_ARGS:-} metadata --format-version 1 --no-deps)
target=$(printf '%s' "$metadata" | plutil -extract target_directory raw -o - -)
if [ -z "$target" ]; then
    echo "cannot tell where cargo builds to" >&2
    exit 1
fi

if $universal; then
    # shellcheck disable=SC2086
    cargo ${CARGO_ARGS:-} build --release --target aarch64-apple-darwin
    # shellcheck disable=SC2086
    cargo ${CARGO_ARGS:-} build --release --target x86_64-apple-darwin
    lipo -create \
        "$target/aarch64-apple-darwin/release/fasttext" \
        "$target/x86_64-apple-darwin/release/fasttext" \
        -output "$app/Contents/MacOS/fastText"
else
    # shellcheck disable=SC2086
    cargo ${CARGO_ARGS:-} build --release
    cp "$target/release/fasttext" "$app/Contents/MacOS/fastText"
fi

sed "s/__VERSION__/$version/g" resources/Info.plist > "$app/Contents/Info.plist"
cp resources/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"

codesign --force --sign - "$app"

echo "$app ($version, $(lipo -archs "$app/Contents/MacOS/fastText"))"
