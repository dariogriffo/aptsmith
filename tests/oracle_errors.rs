//! Every failure kind the mirror can meet, run through the command line of
//! both tools: same exit status, same messages, same tree afterwards.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Deb, Dist, Pair, Src, run, same_as_reprepro};

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn inc(suite: &str, files: &[&Path]) -> Vec<String> {
    let mut v = s(&["--export=never", "-C", "main", "includedeb", suite]);
    v.extend(files.iter().map(|p| p.to_string_lossy().into_owned()));
    v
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

/// Every kind of .deb reprepro refuses, by label.
fn bad_debs(p: &Pair) -> Vec<(String, PathBuf)> {
    const BASE: &str = "Package: ok\nVersion: 1.0-1\nArchitecture: amd64\nMaintainer: T <t@i>\n\
                        Section: utils\nPriority: optional\nDescription: x\n";
    let drop = |f: &str| {
        BASE.lines()
            .filter(|l| !l.starts_with(f))
            .map(|l| format!("{l}\n"))
            .collect::<String>()
    };
    let mut controls: Vec<(&str, String)> = vec![
        ("nosection", drop("Section:")),
        ("nopriority", drop("Priority:")),
        ("nopackage", drop("Package:")),
        ("noversion", drop("Version:")),
        ("noarch", drop("Architecture:")),
        ("nomaint", drop("Maintainer:")),
        ("nodesc", drop("Description:")),
        ("upper", BASE.replace("Package: ok", "Package: UPPER")),
        (
            "spacever",
            BASE.replace("Version: 1.0-1", "Version: 1.0 -1"),
        ),
        (
            "i386",
            BASE.replace("Architecture: amd64", "Architecture: i386"),
        ),
    ];
    let mut out: Vec<(String, PathBuf)> = controls
        .drain(..)
        .map(|(label, c)| {
            let mut d = Deb::new("x", "1.0-1", "amd64");
            d.raw_control = Some(c);
            (label.to_string(), d.build(&p.fixtures.join(label)))
        })
        .collect();
    let junk = p.fixtures.join("junk.deb");
    std::fs::write(&junk, "garbage\n").unwrap();
    out.push(("junk".into(), junk));
    let dir = p.fixtures.join("noctl");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("debian-binary"), "2.0\n").unwrap();
    run(Command::new("ar")
        .current_dir(&dir)
        .args(["rc", "noctl.deb", "debian-binary"]));
    out.push(("noctl".into(), dir.join("noctl.deb")));
    out.push(("missing".into(), p.fixtures.join("missing_1.0_amd64.deb")));
    out
}

#[test]
fn each_refused_deb_alone() {
    let p = Pair::new();
    let cmds: Vec<Vec<String>> = bad_debs(&p)
        .iter()
        .map(|(_, f)| inc("trixie", &[f]))
        .collect();
    same_as_reprepro(&p, "alone", &[Dist::new("trixie")], &[], &cmds);
}

#[test]
fn a_bad_file_does_not_stop_the_batch() {
    let p = Pair::new();
    let good1 = Deb::new("good-one", "1.0-1", "amd64").build(&p.fixtures.join("g1"));
    let good2 = Deb::new("good-two", "1.0-1", "all").build(&p.fixtures.join("g2"));
    let have = Deb::new("have", "1.0-1", "amd64").build(&p.fixtures.join("h"));
    let mut conflict = Deb::new("have", "1.0-1", "amd64");
    conflict.files = vec![("usr/share/doc/have/OTHER".into(), "x\n".into())];
    let conflict = conflict.build(&p.fixtures.join("conflict"));
    let bad = bad_debs(&p);
    // Good files before, between and after every bad one, an already
    // included file (skipped) and a different file under its pool path.
    let mut batch: Vec<&Path> = vec![&good1, &have];
    for (_, f) in &bad {
        batch.push(f);
    }
    batch.extend([&conflict as &Path, &good2]);
    let cmds = vec![
        inc("trixie", &[&have]),
        inc("trixie", &batch),
        s(&["export", "trixie"]),
    ];
    same_as_reprepro(&p, "batch", &[Dist::new("trixie")], &[], &cmds);
}

#[test]
fn accepted_with_a_warning() {
    let p = Pair::new();
    let mut odd = Deb::new("odd", "a1.0", "amd64");
    odd.raw_control = Some(
        "Package: odd\nVersion: a1.0\nArchitecture: amd64\nMaintainer: T <t@i>\n\
         Section: utils\nPriority: optional\nDescription: x\n"
            .into(),
    );
    let odd = odd.build(&p.fixtures);
    same_as_reprepro(
        &p,
        "warn",
        &[Dist::new("trixie")],
        &[],
        &[inc("trixie", &[&odd]), s(&["export", "trixie"])],
    );
}

#[test]
fn source_failures() {
    let p = Pair::new();
    let good = Src::new("tool", "1.0-1").build(&p.fixtures.join("good"));
    // A listed file missing.
    let gone = Src::new("gone", "1.0-1").build(&p.fixtures.join("gone"));
    std::fs::remove_file(p.fixtures.join("gone/gone_1.0-1.debian.tar.xz")).unwrap();
    // A listed file changed after the .dsc was made.
    let changed = Src::new("changed", "1.0-1").build(&p.fixtures.join("changed"));
    let f = p.fixtures.join("changed/changed_1.0-1.debian.tar.xz");
    let mut bytes = std::fs::read(&f).unwrap();
    bytes.extend_from_slice(b"tail");
    std::fs::write(&f, bytes).unwrap();
    // The same upstream version with another orig tarball: the pool's
    // copy wins and the .dsc is refused.
    let mut other = Src::new("tool", "1.0-2");
    other.upstream = "another upstream\n".into();
    let other = other.build(&p.fixtures.join("other"));
    // No priority anywhere.
    let mut nopri = Src::new("nopri", "1.0-1");
    nopri.priority = None;
    let nopri = nopri.build(&p.fixtures.join("nopri"));
    let wrong_ext = p.fixtures.join("good/tool_1.0-1.txt");
    std::fs::write(&wrong_ext, "x").unwrap();
    let cmds = vec![
        dsc("trixie", &good),
        dsc("trixie", &gone),
        dsc("trixie", &changed),
        dsc("trixie", &other),
        dsc("trixie", &nopri),
        dsc("trixie", &p.fixtures.join("nothere_1.0-1.dsc")),
        dsc("trixie", &wrong_ext),
        dsc("nosuchsuite", &good),
        inc("nosuchsuite", &[&good]),
        s(&["export", "trixie"]),
    ];
    same_as_reprepro(&p, "src", &[Dist::new("trixie")], &[], &cmds);
}
