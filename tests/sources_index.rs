//! Sources entries built by aptsmith equal reprepro's, byte for byte, and
//! .dsc refusals match reprepro's messages.

mod common;

use std::io::Read;
use std::path::PathBuf;

use aptsmith::{dsc, packages, sources};
use common::{Dist, Pair, Src, Tool};

fn gunzip(p: &std::path::Path) -> String {
    let mut s = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(p).unwrap())
        .read_to_string(&mut s)
        .unwrap();
    s
}

/// Include each source into its suite with reprepro, export, and compare
/// every suite's Sources with aptsmith's.
fn check(label: &str, srcs: Vec<(&str, Src)>) {
    let pair = Pair::new();
    let suites: Vec<&str> = {
        let mut v: Vec<&str> = srcs.iter().map(|(s, _)| *s).collect();
        v.sort();
        v.dedup();
        v
    };
    let dists: Vec<Dist> = suites.iter().map(|s| Dist::new(s)).collect();
    let repo = pair.repo(label, Tool::Reprepro, &dists, &[]);
    let mut built: Vec<(&str, PathBuf)> = Vec::new();
    for (suite, s) in &srcs {
        // Each source in its own folder, like the mirror's staging.
        let dsc = s.build(&pair.fixtures.join(format!("{label}-{suite}-{}", s.version)));
        let o = repo.cmd(&[
            "--export=never",
            "-C",
            "main",
            "includedsc",
            suite,
            dsc.to_str().unwrap(),
        ]);
        assert_eq!(o.code, Some(0), "{label}: {o:?}");
        built.push((suite, dsc));
    }
    for suite in &suites {
        let o = repo.cmd(&["export", suite]);
        assert_eq!(o.code, Some(0), "{o:?}");
        let mut entries = Vec::new();
        for (s, path) in &built {
            if s == suite {
                let d = dsc::read(path).unwrap();
                entries.push((d.name.clone(), sources::entry_for(&d, "main")));
            }
        }
        let ours = packages::file(entries.iter().map(|(n, e)| (n.as_str(), e.as_str())));
        let theirs = gunzip(
            &repo
                .outdir()
                .join(format!("dists/{suite}/main/source/Sources.gz")),
        );
        assert!(!theirs.is_empty());
        assert_eq!(ours, theirs, "{label} {suite}");
    }
}

#[test]
fn one_quilt_source() {
    check("quilt", vec![("trixie", Src::new("hello", "1.0-1~griffo"))]);
}

#[test]
fn native_source() {
    check("native", vec![("trixie", Src::new("tool", "2.3"))]);
}

#[test]
fn epoch_source() {
    check(
        "epoch",
        vec![("trixie", Src::new("golang-defaults", "2:1.27~1"))],
    );
}

#[test]
fn several_binaries_and_sorting() {
    let mut a = Src::new("zz-multi", "1.0-1");
    a.binaries = vec![
        ("zz-multi".into(), "any".into()),
        ("zz-multi-doc".into(), "all".into()),
    ];
    a.section = "admin".into();
    check(
        "multi",
        vec![
            ("trixie", a),
            ("trixie", Src::new("aa-first", "0.1-1")),
            ("trixie", Src::new("libfoo", "3-1")),
        ],
    );
}

#[test]
fn shared_orig_in_two_suites() {
    check(
        "shared",
        vec![
            ("bookworm", Src::new("shared", "1.0-1~bookworm")),
            ("trixie", Src::new("shared", "1.0-1~trixie")),
        ],
    );
}

#[test]
fn missing_priority_matches_reprepro() {
    let pair = Pair::new();
    let mut s = Src::new("nopri", "1.0-1");
    s.priority = None;
    let path = s.build(&pair.fixtures);
    let ours = dsc::read(&path).unwrap_err();
    let repo = pair.repo("r", Tool::Reprepro, &[Dist::new("trixie")], &[]);
    let o = repo.cmd(&[
        "--export=never",
        "-C",
        "main",
        "includedsc",
        "trixie",
        path.to_str().unwrap(),
    ]);
    let theirs = format!("{}{}", o.stdout, o.stderr);
    assert!(theirs.contains(&ours), "ours {ours:?}\nreprepro {theirs}");
    assert_ne!(o.code, Some(0));
}
