# Changelog

## 1.2.0 (2026-12-31)

- Accept reprepro's defaults
- README: list where aptsmith is stricter than reprepro

## 1.1.0 (2026-12-31)

- Release workflow: smoke tests use qemu-user
- Release binaries for every Debian architecture
- Release workflow: build first, then commit, tag and publish

## 1.0.0 (2026-12-31)

- README for the public release; release workflow builds and publishes the binary
- License under MIT

## 0.13.0 (2026-12-29)

- real-compare: time with date only, no bc

## 0.12.0 (2026-12-29)

- Remove the Sequoia signer

## 0.11.2 (2026-12-29)

- Tests: only published files, and what the script reads, must match

## 0.11.1 (2026-12-29)

- Ship tools/real-compare.sh in the release tarball

## 0.11.0 (2026-12-29)

- compare command, real-mirror comparison script, stdout buffered like stdio

## 0.10.0 (2026-12-29)

- Cache each staged .deb's control data and checksums

## 0.9.0 (2026-12-29)

- Run the mirror's generate_index.sh with each binary

## 0.8.0 (2026-12-29)

- Errors as reprepro reports them, through the command line
- release.sh: run the checks before changing the version

## 0.7.0 (2026-12-29)

- Format the lanes test
- Test the main and free lanes in one run

## 0.6.0 (2026-12-29)

- list, listfilter and removesrc

## 0.5.0 (2026-12-29)

- removematched and pull, for the alias suites

## 0.4.0 (2026-12-29)

- Signing: optional in-process Sequoia signer, SHA-1 policy test

## 0.3.0 (2026-12-29)

- import: take over a tree reprepro published

## 0.2.0 (2026-12-29)

- db: hold the repository with a kernel lock, so a killed run never leaves it locked

## 0.1.0 (2026-12-29)

- Add release.sh (semantic versioning) and --version
- Include engine: pool, state in db/, export and signing, first commands
- dsc: name the found Section/Priority pair (clippy)
- Read .dsc files and build Sources entries as reprepro does
- Packages entries and files, byte for byte as reprepro writes them
- Read .deb files: control paragraph, checksums, reprepro's refusals
- Debian version parsing and comparison, checked against dpkg
- Read reprepro's layout and conf/ (only what the mirror uses)
- compare test: print the report when identical copies differ
- Oracle harness and tree comparator
- Project skeleton: library and binary, pinned toolchain, make check, CI
- Add README: goal, layout and how correctness is proven
