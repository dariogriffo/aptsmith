//! includedeb, includedsc and export: aptsmith against reprepro, command by
//! command and on the final tree.

mod common;

use common::{Deb, Dist, Pair, Src, same_as_reprepro};

fn inc(suite: &str, files: &[&std::path::Path]) -> Vec<String> {
    let mut v: Vec<String> = ["--export=never", "-C", "main", "includedeb", suite]
        .iter()
        .map(|s| s.to_string())
        .collect();
    v.extend(files.iter().map(|p| p.to_string_lossy().into_owned()));
    v
}

fn dsc(suite: &str, file: &std::path::Path) -> Vec<String> {
    [
        "--export=never",
        "-C",
        "main",
        "includedsc",
        suite,
        &file.to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn export(suite: &str) -> Vec<String> {
    vec!["export".into(), suite.into()]
}

#[test]
fn one_deb() {
    let p = Pair::new();
    let a = Deb::new("hello", "1.0-1~griffo", "amd64").build(&p.fixtures);
    same_as_reprepro(
        &p,
        "one",
        &[Dist::new("trixie")],
        &[],
        &[inc("trixie", &[&a]), export("trixie")],
    );
}

#[test]
fn upgrade_skip_and_same_again() {
    let p = Pair::new();
    let v1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("1"));
    let v2 = Deb::new("a", "2.0-1", "amd64").build(&p.fixtures.join("2"));
    same_as_reprepro(
        &p,
        "upgrade",
        &[Dist::new("trixie")],
        &[],
        &[
            inc("trixie", &[&v1]),
            inc("trixie", &[&v2]),
            inc("trixie", &[&v1]),
            inc("trixie", &[&v2]),
            export("trixie"),
        ],
    );
}

#[test]
fn same_path_different_bytes() {
    let p = Pair::new();
    let good = Deb::new("a", "2.0-1", "amd64").build(&p.fixtures.join("good"));
    let mut other = Deb::new("a", "2.0-1", "amd64");
    other.files = vec![("usr/share/doc/a/OTHER".into(), "different\n".into())];
    let bad = other.build(&p.fixtures.join("bad"));
    let v1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("v1"));
    let b = Deb::new("b", "1.0-1", "amd64").build(&p.fixtures.join("b"));
    same_as_reprepro(
        &p,
        "conflict",
        &[Dist::new("trixie"), Dist::new("sid")],
        &[],
        &[
            inc("trixie", &[&good]),
            // Refused, alone.
            inc("sid", &[&bad]),
            // sid gets v1, then a batch upgrades it while another file is
            // refused: the old file must stay in the pool.
            inc("sid", &[&v1]),
            inc("sid", &[&good, &bad, &b]),
            export("trixie"),
            export("sid"),
        ],
    );
}

#[test]
fn arch_all_and_wrong_arch() {
    let p = Pair::new();
    let all = Deb::new("everywhere", "1.0-1", "all").build(&p.fixtures);
    let i386 = Deb::new("x86", "1.0-1", "i386").build(&p.fixtures);
    let arm = Deb::new("armonly", "1.0-1", "arm64").build(&p.fixtures);
    same_as_reprepro(
        &p,
        "archs",
        &[Dist::new("trixie")],
        &[],
        &[inc("trixie", &[&all, &i386, &arm]), export("trixie")],
    );
}

#[test]
fn shared_file_between_suites() {
    let p = Pair::new();
    let v1 = Deb::new("a", "1.0-1~griffo", "amd64").build(&p.fixtures.join("1"));
    let v2 = Deb::new("a", "2.0-1~griffo", "amd64").build(&p.fixtures.join("2"));
    same_as_reprepro(
        &p,
        "shared",
        &[Dist::new("trixie"), Dist::new("sid")],
        &[],
        &[
            inc("trixie", &[&v1]),
            inc("sid", &[&v1]),
            // trixie moves on; sid still uses v1, so it stays.
            inc("trixie", &[&v2]),
            inc("sid", &[&v2]),
            export("trixie"),
            export("sid"),
        ],
    );
}

#[test]
fn sources_upgrade_share_and_conflict() {
    let p = Pair::new();
    let s1 = Src::new("tool", "1.0-1~bookworm").build(&p.fixtures.join("s1"));
    let s2 = Src::new("tool", "1.0-1~trixie").build(&p.fixtures.join("s2"));
    let s3 = Src::new("tool", "1.0-2~trixie").build(&p.fixtures.join("s3"));
    // Same upstream version, different orig tarball: refused.
    let mut bad = Src::new("tool", "1.0-3~trixie");
    bad.upstream = "changed upstream\n".into();
    let s4 = bad.build(&p.fixtures.join("s4"));
    let native = Src::new("nat", "2.0").build(&p.fixtures.join("n"));
    same_as_reprepro(
        &p,
        "sources",
        &[Dist::new("bookworm"), Dist::new("trixie")],
        &[],
        &[
            dsc("bookworm", &s1),
            dsc("trixie", &s2),
            dsc("trixie", &s3),
            dsc("trixie", &s2),
            dsc("trixie", &s4),
            dsc("trixie", &native),
            export("bookworm"),
            export("trixie"),
        ],
    );
}

#[test]
fn source_into_suite_without_source() {
    let p = Pair::new();
    let s = Src::new("tool", "1.0-1").build(&p.fixtures);
    let mut d = Dist::new("trixie");
    d.architectures = "amd64 arm64".into();
    same_as_reprepro(
        &p,
        "nosource",
        &[d],
        &[],
        &[dsc("trixie", &s), export("trixie")],
    );
}

#[test]
fn architecture_order_in_conf() {
    let p = Pair::new();
    let a = Deb::new("a", "1.0-1", "all").build(&p.fixtures);
    let s = Src::new("a", "1.0-1").build(&p.fixtures.join("s"));
    let mut d = Dist::new("trixie");
    d.architectures = "arm64 source amd64".into();
    same_as_reprepro(
        &p,
        "order",
        &[d],
        &[],
        &[inc("trixie", &[&a]), dsc("trixie", &s), export("trixie")],
    );
}

#[test]
fn export_of_empty_suite() {
    let p = Pair::new();
    same_as_reprepro(
        &p,
        "empty",
        &[Dist::new("trixie")],
        &[],
        &[export("trixie")],
    );
}

#[test]
fn missing_file_and_bad_extension() {
    let p = Pair::new();
    let missing = p.fixtures.join("nope_1.0_amd64.deb");
    let wrong = p.fixtures.join("x.txt");
    same_as_reprepro(
        &p,
        "missing",
        &[Dist::new("trixie")],
        &[],
        &[
            inc("trixie", &[&missing]),
            inc("trixie", &[&wrong]),
            export("trixie"),
        ],
    );
}

/// Signed in-process with Sequoia from a key file: the tree still equals
/// reprepro's (signed with gpg), and both verify with gpgv and sqv.
#[cfg(feature = "sequoia")]
#[test]
fn sequoia_signer() {
    use common::{Tool, run};
    let p = Pair::new();
    let a = Deb::new("hello", "1.0-1~griffo", "amd64").build(&p.fixtures);
    let s = Src::new("hello", "1.0-1~griffo").build(&p.fixtures.join("s"));
    let keyfile = p.fixtures.join("secret.pgp");
    let out = run(std::process::Command::new("gpg")
        .env("GNUPGHOME", &p.key.gnupg_home)
        .args(["--batch", "--export-secret-keys", &p.key.fingerprint]));
    std::fs::write(&keyfile, out.stdout).unwrap();
    let dists = [Dist::new("trixie")];
    let rr = p.repo("rr", Tool::Reprepro, &dists, &[]);
    let ap = p.repo("ap", Tool::Aptsmith, &dists, &[]);
    for r in [&rr, &ap] {
        let c = inc("trixie", &[&a]);
        assert_eq!(
            r.cmd(&c.iter().map(String::as_str).collect::<Vec<_>>())
                .code,
            Some(0)
        );
        let c = dsc("trixie", &s);
        assert_eq!(
            r.cmd(&c.iter().map(String::as_str).collect::<Vec<_>>())
                .code,
            Some(0)
        );
    }
    assert_eq!(rr.cmd(&["export"]).code, Some(0));
    // No gpg involved: an empty GNUPGHOME would not have the key anyway.
    let o = ap.cmd(&["--sign-key-file", &keyfile.to_string_lossy(), "export"]);
    assert_eq!(o.code, Some(0), "{o:?}");
    let report = aptsmith::compare::compare_trees(
        &rr.outdir(),
        &ap.outdir(),
        &aptsmith::compare::Options {
            keyring: p.key.keyring.clone(),
        },
    );
    assert!(report.is_empty(), "{report}");
}

/// A staged file rewritten under the same path between commands is read
/// again (the cache must never hide a change).
#[test]
fn same_path_rewritten_between_commands() {
    use common::{Tool, normalized};
    let p = Pair::new();
    let v1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("v1"));
    let v2 = Deb::new("a", "2.0-1", "amd64").build(&p.fixtures.join("v2"));
    let mut other = Deb::new("a", "2.0-1", "amd64");
    other.files = vec![("usr/share/doc/a/OTHER".into(), "x\n".into())];
    let other = other.build(&p.fixtures.join("other"));
    let staged = p.fixtures.join("staged/a.deb");
    std::fs::create_dir_all(staged.parent().unwrap()).unwrap();
    let dists = [Dist::new("trixie"), Dist::new("sid")];
    let rr = p.repo("rr", Tool::Reprepro, &dists, &[]);
    let ap = p.repo("ap", Tool::Aptsmith, &dists, &[]);
    for (content, suite) in [
        (&v1, "trixie"),
        (&v2, "trixie"),
        (&other, "sid"),
        (&other, "trixie"),
    ] {
        // Rewrite in place, keeping the path (and here the size may match).
        std::fs::write(&staged, std::fs::read(content).unwrap()).unwrap();
        let c = inc(suite, &[&staged]);
        let args: Vec<&str> = c.iter().map(String::as_str).collect();
        let (x, y) = (rr.cmd(&args), ap.cmd(&args));
        assert_eq!(
            (x.code, normalized(&x, &rr.root)),
            (y.code, normalized(&y, &ap.root)),
            "{suite}\nreprepro: {x:?}\naptsmith: {y:?}"
        );
    }
    for r in [&rr, &ap] {
        r.cmd(&["export"]);
    }
    let report = aptsmith::compare::compare_trees(
        &rr.outdir(),
        &ap.outdir(),
        &aptsmith::compare::Options {
            keyring: p.key.keyring.clone(),
        },
    );
    assert!(report.is_empty(), "{report}");
}
