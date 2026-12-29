//! import: aptsmith takes over a tree reprepro built, exports the same
//! tree, and then goes on exactly as reprepro does.

mod common;

use std::process::Command;

use common::{Deb, Dist, Pair, Repo, Src, Tool, normalized, run};

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn inc(suite: &str, f: &std::path::Path) -> Vec<String> {
    s(&[
        "--export=never",
        "-C",
        "main",
        "includedeb",
        suite,
        &f.to_string_lossy(),
    ])
}

fn dsc(suite: &str, f: &std::path::Path) -> Vec<String> {
    s(&[
        "--export=never",
        "-C",
        "main",
        "includedsc",
        suite,
        &f.to_string_lossy(),
    ])
}

fn args(c: &[String]) -> Vec<&str> {
    c.iter().map(String::as_str).collect()
}

fn same_tree(p: &Pair, a: &Repo, b: &Repo) {
    let r = aptsmith::compare::compare_trees(
        &a.outdir(),
        &b.outdir(),
        &aptsmith::compare::Options {
            keyring: p.key.keyring.clone(),
        },
    );
    assert!(r.is_empty(), "{r}");
}

/// Copy the published tree (dists/ and pool/) of `from` into `to`.
fn copy_published(from: &Repo, to: &Repo) {
    for d in ["dists", "pool"] {
        run(Command::new("cp")
            .arg("-a")
            .arg(from.outdir().join(d))
            .arg(to.outdir()));
    }
}

#[test]
fn takes_over_and_continues() {
    let p = Pair::new();
    let a1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("a1"));
    let a2 = Deb::new("a", "2.0-1", "amd64").build(&p.fixtures.join("a2"));
    let all = Deb::new("libthing", "1.0-1", "all").build(&p.fixtures.join("all"));
    let mut other = Deb::new("c", "2.0-1", "amd64");
    other.files = vec![("usr/share/doc/c/OTHER".into(), "x\n".into())];
    let bad = other.build(&p.fixtures.join("bad"));
    let c1 = Deb::new("c", "1.0-1", "amd64").build(&p.fixtures.join("c1"));
    let c2 = Deb::new("c", "2.0-1", "amd64").build(&p.fixtures.join("c2"));
    let s1 = Src::new("tool", "1.0-1~trixie").build(&p.fixtures.join("s1"));
    let s2 = Src::new("tool", "1.0-2~trixie").build(&p.fixtures.join("s2"));
    let dists = [Dist::new("trixie"), Dist::new("sid")];

    let rr = p.repo("before", Tool::Reprepro, &dists, &[]);
    for c in [
        inc("trixie", &a1),
        inc("sid", &a1),
        inc("sid", &all),
        inc("sid", &c1),
        dsc("trixie", &s1),
    ] {
        assert_eq!(rr.cmd(&args(&c)).code, Some(0));
    }
    // An error leaves a file the indices no longer name.
    rr.cmd(&args(&s(&[
        "--export=never",
        "-C",
        "main",
        "includedeb",
        "sid",
        &c2.to_string_lossy(),
        &bad.to_string_lossy(),
    ])));
    rr.cmd(&["export"]);

    let ap = p.repo("after", Tool::Aptsmith, &dists, &[]);
    copy_published(&rr, &ap);
    let o = ap.cmd(&["import", "--dry-run"]);
    assert_eq!(o.code, Some(0), "{o:?}");
    assert!(o.stdout.contains("1 named by no index"), "{o:?}");
    assert!(!ap.dbdir().join("aptsmith-state.json").exists());
    let o = ap.cmd(&["import"]);
    assert_eq!(o.code, Some(0), "{o:?}");
    assert_eq!(
        ap.cmd(&["import"]).code,
        Some(255),
        "a second import is refused"
    );
    assert_eq!(ap.cmd(&["export"]).code, Some(0));
    same_tree(&p, &rr, &ap);

    // From here, both tools must behave the same.
    for c in [
        inc("trixie", &a2),
        inc("trixie", &bad),
        inc("sid", &a1),
        dsc("trixie", &s2),
        dsc("trixie", &s1),
        s(&["export"]),
    ] {
        let (x, y) = (rr.cmd(&args(&c)), ap.cmd(&args(&c)));
        assert_eq!(
            (x.code, normalized(&x, &rr.root)),
            (y.code, normalized(&y, &ap.root)),
            "{c:?}\nreprepro: {x:?}\naptsmith: {y:?}"
        );
    }
    same_tree(&p, &rr, &ap);
}

#[test]
fn refuses_a_damaged_tree() {
    let p = Pair::new();
    let a1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures);
    let dists = [Dist::new("trixie")];
    let rr = p.repo("src", Tool::Reprepro, &dists, &[]);
    rr.cmd(&args(&inc("trixie", &a1)));
    rr.cmd(&["export"]);
    let ap = p.repo("dst", Tool::Aptsmith, &dists, &[]);
    copy_published(&rr, &ap);
    let deb = ap.outdir().join("pool/main/a/a/a_1.0-1_amd64.deb");
    std::fs::write(&deb, b"changed").unwrap();
    let o = ap.cmd(&["import"]);
    assert_eq!(o.code, Some(255));
    assert!(o.stderr.contains("does not match its index entry"), "{o:?}");
    assert!(!ap.dbdir().join("aptsmith-state.json").exists());
    std::fs::remove_file(&deb).unwrap();
    let o = ap.cmd(&["import"]);
    assert!(
        o.stderr.contains("named by an index but not in the pool"),
        "{o:?}"
    );
}
