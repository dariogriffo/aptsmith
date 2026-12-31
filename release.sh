#!/bin/bash
# Release aptsmith with semantic versioning.
#
#   ./release.sh 0.2.0
#
# Checks that main is clean and up to date, sets the version in Cargo.toml,
# runs every check, adds a CHANGELOG.md section from the commits since the
# last release, commits "Release <version>", tags v<version>, pushes, and
# publishes a GitHub release with the x86_64 Linux binary and its SHA256.
#
# 0.x.y releases are for work in progress. 1.0.0 is released only when
# Dario decides aptsmith is ready.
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

# Checks first, so a failure leaves the tree as it was.
make check
sed -i "0,/^version = \".*\"$/s//version = \"$version\"/" Cargo.toml
cargo update -q -p aptsmith
cargo build -q --release --locked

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

git add Cargo.toml Cargo.lock CHANGELOG.md
git commit -q -m "Release $version"
git tag -a "$tag" -m "aptsmith $version"
git push -q origin main "$tag"

dist=$(mktemp -d)
trap 'rm -rf "$dist"' EXIT
name="aptsmith-$version-x86_64-linux"
mkdir "$dist/$name"
cp target/release/aptsmith README.md CHANGELOG.md LICENSE tools/real-compare.sh "$dist/$name/"
tar -C "$dist" -czf "$dist/$name.tar.gz" "$name"
(cd "$dist" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
gh release create "$tag" "$dist/$name.tar.gz" "$dist/$name.tar.gz.sha256" \
    --title "aptsmith $version" --notes "$notes" \
    $([[ "$version" == 0.* ]] && echo --prerelease)
echo "Released $tag"
