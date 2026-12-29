#!/bin/bash
# T19: reprepro and aptsmith on copies of the real mirror, compared.
#
#   tools/real-compare.sh <mirror-dir> <work-dir> <aptsmith-binary>
#
# <mirror-dir> is the deb.griffo.io checkout the server runs (with apt/,
# apt-free/, reprepro/, reprepro-free/, deb/, src/, free/). It is only read.
# <work-dir> must be on the same filesystem (pool and staged files are
# hard-linked, not copied; neither tool changes a file in place).
#
# 1. reprepro copy: mirror with its reprepro db, as it is now.
# 2. aptsmith copy: same tree without reprepro's db; `aptsmith import`
#    takes over the published apt/ and apt-free/ trees.
# 3. generate_index.sh runs in each copy (aptsmith as `reprepro` on PATH).
#    Nothing is synced or published: the script only writes inside the copy.
# 4. Both outputs are compared (dists/ and pool/), signatures checked with
#    the mirror's public key.
set -euo pipefail

mirror=$(realpath "$1")
work=$(realpath -m "$2")
aptsmith=$(realpath "$3")
[[ -f "$mirror/generate_index.sh" ]] || { echo "$mirror is not the mirror checkout" >&2; exit 1; }
[[ ! -e "$work" ]] || { echo "$work exists; give a new directory" >&2; exit 1; }
mkdir -p "$work"
# gpgv wants a binary keyring.
keyring="$work/mirror-key.gpg"
gpg --dearmor < "$mirror/EA0F721D231FDD3A0A17B9AC7808B4DD62C41256.asc" > "$keyring"

copy() {
    # copy <dest> <with-reprepro-db: yes|no>
    local d=$1 db=$2 top
    mkdir -p "$d"
    for top in "$mirror"/* "$mirror"/.[!.]*; do
        case "$(basename "$top")" in
            apt|apt-free|reprepro|reprepro-free|.git) ;;
            deb|src|free) cp -al "$top" "$d/" ;;
            *) cp -a "$top" "$d/" ;;
        esac
    done
    for lane in apt apt-free; do
        [[ -d "$mirror/$lane" ]] || continue
        mkdir -p "$d/$lane"
        cp -a "$mirror/$lane/dists" "$d/$lane/"
        cp -al "$mirror/$lane/pool" "$d/$lane/"
    done
    for r in reprepro reprepro-free; do
        [[ -d "$mirror/$r" ]] || continue
        mkdir -p "$d/$r"
        cp -a "$mirror/$r/conf" "$d/$r/"
        if [[ $db == yes && -d "$mirror/$r/db" ]]; then cp -a "$mirror/$r/db" "$d/$r/"; fi
    done
}

echo "== copying"
copy "$work/reprepro" yes
copy "$work/aptsmith" no
mkdir -p "$work/shim"
ln -s "$aptsmith" "$work/shim/reprepro"

echo "== aptsmith import"
for lane in "apt reprepro" "apt-free reprepro-free"; do
    set -- $lane
    [[ -d "$work/aptsmith/$1" ]] || continue
    (cd "$work/aptsmith/$1" && "$aptsmith" --dbdir "../$2/db" --confdir "../$2/conf" import) \
        | tee "$work/import-$1.log" | grep -v '^unreferenced:' || true
done

run() {
    # run <tool>
    local t0 t1 rc=0
    t0=$(date +%s%N)
    if [[ $1 == aptsmith ]]; then
        (cd "$work/aptsmith" && PATH="$work/shim:$PATH" bash generate_index.sh) > "$work/run-$1.log" 2>&1 || rc=$?
    else
        (cd "$work/reprepro" && bash generate_index.sh) > "$work/run-$1.log" 2>&1 || rc=$?
    fi
    t1=$(date +%s%N)
    ms=$(( (t1 - t0) / 1000000 ))
    printf '%s: exit %s, %d.%d s\n' "$1" "$rc" $((ms / 1000)) $((ms % 1000 / 100))
}

echo "== generate_index.sh"
run reprepro
run aptsmith
sed "s|$work/reprepro|<root>|g" "$work/run-reprepro.log" > "$work/run-reprepro.norm"
sed "s|$work/aptsmith|<root>|g" "$work/run-aptsmith.log" > "$work/run-aptsmith.norm"
if diff -q "$work/run-reprepro.norm" "$work/run-aptsmith.norm" > /dev/null; then
    echo "script output: same"
else
    echo "script output: differs (diff $work/run-reprepro.norm $work/run-aptsmith.norm)"
fi

echo "== compare"
status=0
for lane in apt apt-free; do
    [[ -d "$work/reprepro/$lane" ]] || continue
    echo "-- $lane"
    "$aptsmith" compare --keyring "$keyring" "$work/reprepro/$lane" "$work/aptsmith/$lane" \
        | tee "$work/compare-$lane.log" | head -100 || status=1
done
echo
echo "Logs in $work. Remove it when done: rm -rf $work"
exit $status
