#!/bin/sh
# Prints, for the packaging workflow, "version=…": what to name the packages
# of this build; and "tag=…" when they are to go into a release, the tag of
# that release.
#
# They go into a release when a tag was pushed, and when a run started by
# hand was asked to (RELEASE=true: the "放进 Releases" box). Either way the
# release is for the version in Cargo.toml, since that is the one the app
# itself reports: a pushed tag has to say the same, and a run started by hand
# takes its tag from it. Packages that go into no release are named with the
# commit appended to that version, unless the run was started from a tag.
#
# Reads GITHUB_EVENT_NAME, GITHUB_REF_TYPE, GITHUB_REF_NAME and GITHUB_SHA,
# as GitHub Actions sets them, and RELEASE.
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
fi

if [ "${GITHUB_EVENT_NAME:-}" = "push" ] || [ "${RELEASE:-}" = "true" ]; then
    echo "version=$manifest"
    echo "tag=v$manifest"
elif [ "${GITHUB_REF_TYPE:-}" = "tag" ]; then
    echo "version=$manifest"
else
    commit=$(printf '%s' "${GITHUB_SHA:-local}" | cut -c1-7)
    echo "version=$manifest-$commit"
fi
