# Benchmarks

`bench/bench.sh <workdir> <packages> <size-kib>` runs the mirror's own
`generate_index.sh` (snapshot in `tests/data/mirror`) with reprepro, then
with aptsmith installed as `reprepro`, on a synthetic tree shaped like the
mirror's: dist-agnostic `.deb` files in `deb/common`, linked into all 9
suites, plus the 5 alias suites and the free lane from the real conf.

## 2026-12-29, v0.10.0

200 packages of 2 MiB (amd64 + arm64, and an `all` package for one in
three): 4670 staged `.deb` links. Local NVMe disk.

| run | reprepro | aptsmith | speed-up |
|---|---:|---:|---:|
| full first run | 54.0 s | 13.9 s | 3.9× |
| unchanged rerun | 45.8 s | 10.8 s | 4.3× |
| one new package | 44.0 s | 10.9 s | 4.0× |

Of each run, **8.8 s is the script itself**, measured with a `reprepro`
that does nothing. Most of it is one `readlink -f` process per staged file
in `staged()`, plus gpg. Without that floor, the tools' own time for an
unchanged rerun is about **37 s for reprepro and 2 s for aptsmith (≈18×)**.

Before the file cache (v0.9.0), aptsmith took about as long as reprepro
(43.7 s, 44.7 s and 45.0 s for the three runs): both read and hash every
staged file in every suite on every run.

What makes the difference:
- `db/aptsmith-cache.json` keeps each staged `.deb`'s control paragraph and
  checksums, keyed by path and used only while the file's device, inode,
  size, modification and change times are unchanged. Files linked into 9
  suites are read once, and an unchanged rerun reads none.
- A file already in the pool is compared using the cached checksums, not
  hashed again.
