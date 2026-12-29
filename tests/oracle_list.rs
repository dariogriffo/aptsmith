//! list, listfilter and removesrc, as the mirror script runs them.

mod common;

use std::path::{Path, PathBuf};

use common::{Deb, Dist, Pair, Src, same_as_reprepro};

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn inc(suite: &str, f: &Path) -> Vec<String> {
    s(&[
        "--export=never",
        "-C",
        "main",
        "includedeb",
        suite,
        &f.to_string_lossy(),
    ])
}

fn dsc(suite: &str, f: &Path) -> Vec<String> {
    s(&[
        "--export=never",
        "-C",
        "main",
        "includedsc",
        suite,
        &f.to_string_lossy(),
    ])
}

fn list_sources(suite: &str) -> Vec<String> {
    s(&[
        "-T",
        "dsc",
        "--list-format",
        "${package} ${version}\\n",
        "list",
        suite,
    ])
}

fn listfilter(suite: &str, prefix: &str) -> Vec<String> {
    s(&[
        "--list-format",
        "${$source}\\n",
        "listfilter",
        suite,
        &format!("$Source (% {prefix}*)"),
    ])
}

/// A golang-1.N series: source, and two binaries built from it.
fn golang(p: &Pair, minor: u32) -> (PathBuf, PathBuf, PathBuf) {
    let src = format!("golang-1.{minor}");
    let v = format!("1.{minor}.1-1~griffo");
    let dir = p.fixtures.join(&src);
    let mut sp = Src::new(&src, &v);
    sp.binaries = vec![
        (format!("{src}-go"), "any".into()),
        (format!("{src}-doc"), "all".into()),
    ];
    let mut go = Deb::new(&format!("{src}-go"), &v, "amd64");
    go.source = Some(src.clone());
    let mut doc = Deb::new(&format!("{src}-doc"), &v, "all");
    doc.source = Some(src.clone());
    (sp.build(&dir.join("s")), go.build(&dir), doc.build(&dir))
}

#[test]
fn golang_series_is_retired() {
    let p = Pair::new();
    let (s27, go27, doc27) = golang(&p, 27);
    let (s28, go28, doc28) = golang(&p, 28);
    let other = Deb::new("golangci-lint", "2.0-1", "amd64").build(&p.fixtures.join("o"));
    let mut cmds = vec![
        inc("trixie", &go27),
        inc("trixie", &doc27),
        dsc("trixie", &s27),
        inc("trixie", &other),
        list_sources("trixie"),
        listfilter("trixie", "golang-1."),
        inc("trixie", &go28),
        inc("trixie", &doc28),
        dsc("trixie", &s28),
        listfilter("trixie", "golang-1."),
        // The script retires every series but the staged one.
        s(&["--export=never", "removesrc", "trixie", "golang-1.27"]),
        listfilter("trixie", "golang-1."),
        list_sources("trixie"),
        // Nothing left to remove, with and without a version.
        s(&["--export=never", "removesrc", "trixie", "golang-1.27"]),
        s(&[
            "--export=never",
            "removesrc",
            "trixie",
            "golang-1.28",
            "9.9-9",
        ]),
        s(&["export", "trixie"]),
    ];
    // The default list format, a name, and an empty suite.
    cmds.extend([
        s(&["list", "trixie"]),
        s(&["list", "trixie", "golang-1.28-doc"]),
        s(&["list", "sid"]),
        s(&["-T", "dsc", "list", "sid"]),
        s(&["list", "nosuchsuite"]),
        listfilter("nosuchsuite", "golang-1."),
    ]);
    same_as_reprepro(
        &p,
        "golang",
        &[Dist::new("trixie"), Dist::new("sid")],
        &[],
        &cmds,
    );
}

#[test]
fn removesrc_with_version_keeps_other_suites() {
    let p = Pair::new();
    let (s27, go27, doc27) = golang(&p, 27);
    let cmds = vec![
        inc("trixie", &go27),
        inc("trixie", &doc27),
        dsc("trixie", &s27),
        inc("sid", &go27),
        s(&[
            "--export=never",
            "removesrc",
            "trixie",
            "golang-1.27",
            "1.27.1-1~griffo",
        ]),
        s(&["list", "trixie"]),
        s(&["list", "sid"]),
        s(&["export"]),
    ];
    same_as_reprepro(
        &p,
        "version",
        &[Dist::new("trixie"), Dist::new("sid")],
        &[],
        &cmds,
    );
}
