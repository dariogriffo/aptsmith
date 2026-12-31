#!/bin/bash
# Release aptsmith with semantic versioning.
#
#   ./release.sh 0.2.0
#
# Checks that main is clean and up to date and that <version> is new, runs
# every check, then starts .github/workflows/release.yml. The workflow builds
# the binary first; only if the build passes does it set the version, add the
# CHANGELOG.md section, commit "Release <version>", tag v<version>, push and
# publish the GitHub release. A failed build leaves no commit, tag or release.
set -euo pipefail

version=${1:-}
if [[ ! "$version" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
    echo "usage: $0 <major>.<minor>.<patch>" >&2
    exit 1
fi
tag="v$version"

cd "$(dirname "$0")"
if [[ "$(git branch --show-current)" != main ]]; then
    echo "Releases are made from main." >&2
    exit 1
fi
if [[ -n "$(git status --porcelain)" ]]; then
    echo "The working tree is not clean." >&2
    exit 1
fi
git fetch -q origin
if [[ "$(git rev-parse HEAD)" != "$(git rev-parse origin/main)" ]]; then
    echo "main is not the same as origin/main." >&2
    exit 1
fi
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    echo "$tag already exists." >&2
    exit 1
fi
current=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
if [[ "$(printf '%s\n%s\n' "$current" "$version" | sort -V | tail -1)" != "$version" \
      || "$current" == "$version" && -n "$(git tag -l "v$current")" ]]; then
    echo "$version is not newer than $current." >&2
    exit 1
fi

# Checks first. Nothing is committed or tagged here: the workflow builds the
# binary, and only when that passes does it commit, tag and publish.
make check
gh workflow run release.yml --ref main -f version="$version"
echo "Started the release workflow for $tag:"
sleep 5
gh run list --workflow release.yml --limit 1 --json url --jq '.[0].url'
