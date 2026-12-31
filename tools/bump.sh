#!/bin/bash
# Set the version in Cargo.toml and Cargo.lock and add its CHANGELOG.md
# section from the commits since the last tag. Used by the release workflow.
#
#   tools/bump.sh <version>
set -euo pipefail
version=$1
cd "$(dirname "$0")/.."
sed -i "0,/^version = \".*\"$/s//version = \"$version\"/" Cargo.toml
cargo update -q -p aptsmith

last=$(git describe --tags --abbrev=0 2>/dev/null || true)
range=${last:+$last..}HEAD
notes=$(git log --no-merges --format='- %s' "$range")
{
    echo "# Changelog"
    echo
    echo "## $version ($(date -u +%Y-%m-%d))"
    echo
    echo "$notes"
    if [[ -f CHANGELOG.md ]]; then
        echo
        tail -n +3 CHANGELOG.md
    fi
} > CHANGELOG.md.new
mv CHANGELOG.md.new CHANGELOG.md
