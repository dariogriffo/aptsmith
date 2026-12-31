# aptsmith

Builds and signs the deb.griffo.io apt repository. It replaces the reprepro
steps of `generate_index.sh` in the mirror repo with one fast, purpose-built
Rust tool.

## Goal

From the same staged `.deb` and `.dsc` files and the same `conf/`,
aptsmith produces the same repository reprepro produces today:

- `pool/`, byte for byte;
- `dists/<suite>/`: `Packages`, `Packages.gz`, `Sources.gz` and every
  `Release` file, byte for byte apart from the `Date:` field;
- `Release.gpg` and `InRelease`, which must verify with `gpgv` and `sqv`
  against the same key and sign the same text.

The same rules apply to the 9 suites, the 5 alias suites (Kali, Devuan) and
the free lane.

It keeps reprepro's standard layout (`conf/`, `db/`, `dists/`, `pool/`) and
accepts the same commands and flags the mirror runs today, so switching is
a change of binary name. It covers what this mirror uses only. It is not
a general reprepro replacement.

## How correctness is proven

Every behaviour is checked against a real reprepro run, the oracle. A test
builds a small set of fixture packages, runs reprepro and aptsmith on the
same input into two directories, and compares the trees. See the tickets
for the harness and the comparison rules.

Tests only ever use throwaway signing keys made in a temporary GnuPG home.
The production key is never read, printed, copied or used by tests.

## Work plan

The work is split into tickets (GitHub issues), taken one at a time in
order. Each ticket lists its acceptance criteria and the tests that prove
them.

## Releases

Versions follow semantic versioning. Releases are made with
`./release.sh <version>` from a clean, pushed `main`: it runs every check,
writes the CHANGELOG, tags `v<version>` and publishes the x86_64 Linux
binary on GitHub. 0.x releases are work in progress; 1.0.0 is released
when the tool is accepted for the mirror.

## What must match

Only what is published: `dists/` and `pool/`, as the comparator checks them.
Messages and logs may differ from reprepro's. The exceptions are what the
mirror's script reads: the exit status, the `list`/`listfilter` output and
the `ERROR: '<file>' cannot be included` lines it records as failures.

## Licence

MIT. See [LICENSE](LICENSE).
