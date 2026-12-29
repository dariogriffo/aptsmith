#!/bin/bash
# Benchmark: the mirror's generate_index.sh with reprepro, then with aptsmith
# installed as `reprepro`, on a synthetic tree shaped like the mirror's.
#
#   bench/bench.sh [workdir] [packages] [size-kib]
#
# Each package is one dist-agnostic .deb (amd64 and arm64, plus one `all`
# in three) linked into all 9 suites, as download_bin.sh stages them, plus a
# per-suite source for one in ten. Three runs per tool: a full first run, an
# unchanged rerun (what the mirror does every 30 minutes), and a rerun with
# one new package. Prints a Markdown table.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
work=${1:-$(mktemp -d)}
packages=${2:-200}
size=${3:-2048}
dists=(bookworm trixie forky sid jammy noble questing resolute stonking)

mkdir -p "$work"
cd "$here" && cargo build -q --release
bin="$here/target/release/aptsmith"

export GNUPGHOME="$work/gnupg"
if [[ ! -d "$GNUPGHOME" ]]; then
    mkdir -m 700 "$GNUPGHOME"
    gpg --batch --quiet --passphrase '' --quick-gen-key "Bench <bench@invalid>" ed25519 sign never
fi
fpr=$(gpg --batch --with-colons --list-secret-keys | awk -F: '/^fpr/ {print $10; exit}')

make_deb() {
    # make_deb <out-dir> <name> <version> <arch>
    local out=$1 name=$2 ver=$3 arch=$4 root
    root=$(mktemp -d)
    mkdir -p "$root/DEBIAN" "$root/usr/share/$name"
    head -c "$((size * 1024))" /dev/urandom > "$root/usr/share/$name/data"
    cat > "$root/DEBIAN/control" <<CTL
Package: $name
Version: $ver
Architecture: $arch
Maintainer: Bench <bench@invalid>
Section: utils
Priority: optional
Description: $name benchmark package
 Random content.
CTL
    mkdir -p "$out"
    dpkg-deb --root-owner-group -Znone -b "$root" "$out/${name}_${ver}_${arch}.deb" > /dev/null
    rm -rf "$root"
}

stage() {
    # stage <mirror-root>
    local m=$1 i name a d f
    if [[ ! -d "$work/staged" ]]; then
        echo "Building $packages packages of ${size} KiB..." >&2
        for ((i = 0; i < packages; i++)); do
            name=$(printf 'pkg%04d' "$i")
            for a in amd64 arm64; do make_deb "$work/staged/deb/common" "$name" "1.0-1~griffo" "$a"; done
            if ((i % 3 == 0)); then make_deb "$work/staged/deb/common" "$name-data" "1.0-1~griffo" all; fi
        done
        for d in "${dists[@]}"; do
            mkdir -p "$work/staged/deb/$d"
            for f in "$work/staged/deb/common/"*.deb; do
                ln -s "../common/$(basename "$f")" "$work/staged/deb/$d/"
            done
        done
    fi
    cp -a "$work/staged/deb" "$m/"
}

mirror() {
    # mirror <root>
    local m=$1 lane
    rm -rf "$m"
    mkdir -p "$m/apt"
    for lane in reprepro reprepro-free; do
        mkdir -p "$m/$lane/conf"
        for f in "$here/tests/data/mirror/$lane/conf/"*; do
            sed "s/EA0F721D231FDD3A0A17B9AC7808B4DD62C41256/$fpr/" "$f" > "$m/$lane/conf/$(basename "$f")"
        done
    done
    sed "s/EA0F721D231FDD3A0A17B9AC7808B4DD62C41256/$fpr/" \
        "$here/tests/data/mirror/generate_index.sh" > "$m/generate_index.sh"
    stage "$m"
}

timed() {
    # timed <mirror-root> <path-prefix>: seconds for one generate_index.sh run
    local m=$1 prefix=$2 t0 t1
    t0=$(date +%s.%N)
    (cd "$m" && PATH="$prefix$PATH" bash generate_index.sh > "$m/last.log" 2>&1)
    t1=$(date +%s.%N)
    echo "$t1 - $t0" | bc
}

mkdir -p "$work/shim"
ln -sf "$bin" "$work/shim/reprepro"

declare -A t
for tool in reprepro aptsmith; do
    m="$work/mirror-$tool"
    prefix=""
    [[ $tool == aptsmith ]] && prefix="$work/shim:"
    mirror "$m"
    t[$tool,full]=$(timed "$m" "$prefix")
    t[$tool,again]=$(timed "$m" "$prefix")
    make_deb "$m/deb/common" newpkg "1.0-1~griffo" amd64
    for d in "${dists[@]}"; do ln -s ../common/newpkg_1.0-1~griffo_amd64.deb "$m/deb/$d/"; done
    t[$tool,one]=$(timed "$m" "$prefix")
done

files=$(find "$work/staged/deb" -name '*.deb' | wc -l)
echo
echo "$packages packages, ${size} KiB each; $files staged .deb links over ${#dists[@]} suites"
echo
echo "| run | reprepro | aptsmith | speed-up |"
echo "|---|---:|---:|---:|"
for run in full again one; do
    label=$([[ $run == full ]] && echo "full first run" || ([[ $run == again ]] && echo "unchanged rerun" || echo "one new package"))
    r=${t[reprepro,$run]} a=${t[aptsmith,$run]}
    printf '| %s | %.1f s | %.1f s | %.1f× |\n' "$label" "$r" "$a" "$(echo "$r / $a" | bc -l)"
done
