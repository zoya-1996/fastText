#!/bin/sh
# Prints "version=…" for the packaging workflow: what to name the packages of
# this build.
#
# For a tag it is the tag without its "v", which has to be the version in
# Cargo.toml, since that is the one the app itself reports. For any other
# build it is that version with the commit appended.
#
# Reads GITHUB_REF_TYPE, GITHUB_REF_NAME and GITHUB_SHA, as GitHub Actions
# sets them.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
manifest=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -1)
if [ -z "$manifest" ]; then
    echo "no version found in Cargo.toml" >&2
    exit 1
fi

if [ "${GITHUB_REF_TYPE:-}" = "tag" ]; then
    tagged=${GITHUB_REF_NAME#v}
    if [ "$tagged" != "$manifest" ]; then
        echo "the tag says $tagged, Cargo.toml says $manifest; they have to agree" >&2
        exit 1
    fi
    echo "version=$manifest"
else
    commit=$(printf '%s' "${GITHUB_SHA:-local}" | cut -c1-7)
    echo "version=$manifest-$commit"
fi
