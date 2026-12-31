# aptsmith

A fast replacement for the parts of [reprepro](https://salsa.debian.org/debian/reprepro)
that build and sign an apt repository. It reads the same `conf/`, keeps the
same layout (`conf/`, `db/`, `dists/`, `pool/`), accepts the same commands
and flags, and publishes the same files. Switching is a change of binary
name, within the limits listed under [Defaults and limits](#defaults-and-limits).

aptsmith is a single binary written in Rust.

## Why it exists

aptsmith was built for [deb.griffo.io](https://deb.griffo.io), an apt
repository of current developer tools for Debian and Ubuntu: around 150 tools
across 9 suites (Debian bookworm, trixie, forky and sid; Ubuntu jammy, noble,
questing, resolute and stonking), plus alias suites and a free lane.

Every new upstream release there is staged and published with reprepro. As
the repository grew, reprepro became the slowest step: it re-reads and
re-hashes every staged file for every suite on every run, and its Berkeley
DB database lives on disk. Publishing one new package could take half an
hour, which delays every release that comes after it.

aptsmith does the same job with an in-memory model and a file cache, so it
only reads what changed.

## Results

On a copy of the real deb.griffo.io mirror (all suites, both lanes), both
tools rebuilt the repository from the same input:

| | reprepro | aptsmith |
|---|---:|---:|
| full run | 1721.3 s | 193.4 s |
| differences in `dists/` and `pool/` | | none |

On a synthetic tree shaped like the mirror, an unchanged rerun takes about
37 s of reprepro's own time and about 2 s of aptsmith's. See
[BENCHMARKS.md](BENCHMARKS.md) for the method and every figure.

## Can I use it?

Yes, if your repository is managed with the reprepro commands below.
aptsmith covers what deb.griffo.io uses. It is not a full reprepro: there
are no `update` rules from remote mirrors, no incoming queue and no
`.changes` processing.

| command | notes |
|---|---|
| `includedeb <suite> <file.deb>...` | |
| `includedsc <suite> <file.dsc>...` | |
| `export [<suite>...]` | |
| `list <suite> [<name>]` | |
| `listfilter <suite> <filter>` | with `--list-format` |
| `removesrc <suite> <source> [<version>]` | |
| `removematched <suite> <glob>` | |
| `pull [<suite>...]` | `Pull:` rules between suites of the same repository |
| `import [--dry-run]` | aptsmith only: takes over a tree reprepro published |
| `compare --keyring <file> <left> <right>` | aptsmith only: compares two published trees |

Options: `-b`/`--basedir`, `--confdir`, `--dbdir`, `-C`/`--component`,
`-T dsc`, `--export=never`, `--list-format`.

Like reprepro, aptsmith keeps every earlier inclusion and refuses to
replace a package with an older version.

### Defaults and limits

aptsmith follows reprepro's defaults, each checked against reprepro:

- `Tracking:` may be left out, or set to `minimal`.
- `DscIndices:` may be left out (only `Sources.gz` is written), or set to
  `Sources Release .gz` or `Sources Release . .gz`.
- Commands that change the repository export the suites they changed, as
  reprepro's default `--export=changed` does, unless there was an error.
  `--export=never` leaves that to a later `aptsmith export`.
- `includedeb` and `includedsc` without `-C` use the suite's component
  when it has only one.

Where aptsmith supports less than reprepro, it stops with an error rather
than guess:

- `conf/distributions` accepts only `Codename`, `Suite`, `Architectures`,
  `Components`, `Description`, `SignWith`, `Tracking`, `DscIndices` and
  `Pull`. Any other field (`Origin`, `Label`, `Version`, `Update`, ...)
  is an error.
- `conf/pulls` accepts only `Name` and `From`.
- A suite with several components needs `-C` (reprepro guesses it from
  the package's section).
- `--export` accepts only `never` and `changed`.
- `listfilter` supports only `$Source (% <pattern>)`.
- Source packages (`.dsc`) need both SHA1 and SHA256 checksums.

A minimal setup:

```
# conf/distributions
Codename: stable
Architectures: source amd64 arm64
Components: main
Description: My packages
SignWith: <key fingerprint>
```

```sh
aptsmith -b /srv/repo includedeb stable my-tool_1.0_amd64.deb
```

### Switching from reprepro

1. Install `gpg`: signing uses the `SignWith:` key from
   `conf/distributions`, as reprepro does.
2. Take over the published tree once. Your `dists/` and `pool/` are read
   and checked, and nothing is changed:

   ```sh
   aptsmith -b /srv/repo import --dry-run
   aptsmith -b /srv/repo import
   ```

3. Run your scripts with `aptsmith` in place of `reprepro`, or put it on
   `PATH` under the name `reprepro`.

aptsmith keeps its state in `db/` (`aptsmith-state.json` and
`aptsmith-cache.json`). reprepro's own database is not read or written.

## Install

Download the archive for your architecture from the
[latest release](https://github.com/dariogriffo/aptsmith/releases/latest),
check it against its `.sha256` file and put `aptsmith` on your `PATH`.

Releases ship a binary for amd64, arm64, armhf, i386, riscv64, ppc64el,
loong64 and s390x. All are static except s390x, which needs glibc 2.17 or
newer.

To build from source: `cargo build --release --locked` (the Rust version
is pinned in `rust-toolchain.toml`).

## What must match

Only what is published: `dists/` and `pool/`.

- `pool/`: byte for byte;
- `Packages`, `Packages.gz`, `Sources.gz` and every `Release`: byte for
  byte apart from the `Date:` field;
- `Release.gpg` and `InRelease`: they must verify with `gpgv` and `sqv`
  against the same key and sign the same text.

Messages and logs may differ from reprepro's. The exceptions are what
scripts read: the exit status, the `list`/`listfilter` output and the
`ERROR: '<file>' cannot be included` lines.

## How correctness is proven

Every behaviour is checked against a real reprepro run. A test builds
fixture packages, runs reprepro and aptsmith on the same input into two
directories and compares the trees. The suite also runs deb.griffo.io's own
`generate_index.sh` against both tools.

[`tools/real-compare.sh`](tools/real-compare.sh) does the same on a copy of
a real repository: it hard-links the staged files, runs your script with
each tool and compares the outputs. Nothing is published.

Tests only use throwaway signing keys made in a temporary GnuPG home.

## Development

`make check` runs rustfmt, clippy and the tests. The tests need `reprepro`,
`dpkg-dev`, `gnupg`, `gpgv`, `sqv`, `xz-utils` and `zstd`.

## Releases

Versions follow semantic versioning. `./release.sh <version>`, from a
clean `main` that matches `origin/main`, runs every check and starts the
release workflow. The workflow:

1. builds the binary for every architecture with the new version and runs
   each one (under qemu-user for the foreign ones);
2. only if that passes, sets the version, writes the CHANGELOG section,
   commits `Release <version>`, tags `v<version>` and pushes both;
3. publishes the GitHub release with every archive and its SHA256.

A failed build leaves no commit, tag or release behind.

## Licence

MIT. See [LICENSE](LICENSE).
