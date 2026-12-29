//! removematched and pull, as the mirror fills its alias suites:
//! `removematched <alias> '*'`, `pull <alias>`, `export <alias>`.

mod common;

use common::{Deb, Dist, Pair, PullRule, Src, same_as_reprepro};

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

/// The mirror's three steps for one alias.
fn refresh(alias: &str) -> Vec<Vec<String>> {
    vec![
        s(&["--export=never", "removematched", alias, "*"]),
        s(&["--export=never", "-C", "main", "pull", alias]),
        s(&["export", alias]),
    ]
}

fn rule(name: &str, from: &str) -> PullRule {
    PullRule {
        name: name.into(),
        from: from.into(),
    }
}

#[test]
fn alias_follows_its_source() {
    let p = Pair::new();
    let a1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("a1"));
    let a2 = Deb::new("a", "2.0-1", "amd64").build(&p.fixtures.join("a2"));
    let b = Deb::new("b", "1.0-1", "all").build(&p.fixtures.join("b"));
    let s1 = Src::new("a", "1.0-1").build(&p.fixtures.join("s1"));
    let s2 = Src::new("a", "2.0-1").build(&p.fixtures.join("s2"));
    let dists = [
        Dist::new("forky"),
        Dist::new("kali-rolling").pull("from-testing"),
    ];
    let mut cmds = vec![
        inc("forky", &a1),
        inc("forky", &b),
        dsc("forky", &s1),
        s(&["export", "forky"]),
    ];
    cmds.extend(refresh("kali-rolling"));
    // Upgrade in the source suite.
    cmds.extend([
        inc("forky", &a2),
        dsc("forky", &s2),
        s(&["export", "forky"]),
    ]);
    cmds.extend(refresh("kali-rolling"));
    // Removal in the source suite.
    cmds.extend([
        s(&["--export=never", "removematched", "forky", "b"]),
        s(&["export", "forky"]),
    ]);
    cmds.extend(refresh("kali-rolling"));
    same_as_reprepro(&p, "alias", &dists, &[rule("from-testing", "forky")], &cmds);
}

#[test]
fn pull_without_emptying_first() {
    // What pull itself keeps, drops and upgrades.
    let p = Pair::new();
    let a1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("a1"));
    let a2 = Deb::new("a", "2.0-1", "amd64").build(&p.fixtures.join("a2"));
    let c3 = Deb::new("c", "3.0-1", "amd64").build(&p.fixtures.join("c3"));
    let c1 = Deb::new("c", "1.0-1", "amd64").build(&p.fixtures.join("c1"));
    let only = Deb::new("only-here", "1.0-1", "arm64").build(&p.fixtures.join("o"));
    let dists = [
        Dist::new("trixie"),
        Dist::new("excalibur").pull("from-trixie"),
    ];
    let cmds = vec![
        inc("trixie", &a1),
        inc("trixie", &c1),
        // The alias has its own, newer c and a package trixie lacks.
        inc("excalibur", &c3),
        inc("excalibur", &only),
        s(&["--export=never", "-C", "main", "pull", "excalibur"]),
        inc("trixie", &a2),
        s(&["--export=never", "-C", "main", "pull", "excalibur"]),
        s(&["--export=never", "-C", "main", "pull", "excalibur"]),
        s(&["export"]),
    ];
    same_as_reprepro(
        &p,
        "nodrop",
        &dists,
        &[rule("from-trixie", "trixie")],
        &cmds,
    );
}

#[test]
fn removematched_patterns() {
    let p = Pair::new();
    let names = ["libfoo", "libbar", "foo", "bar-tools"];
    let debs: Vec<_> = names
        .iter()
        .map(|n| Deb::new(n, "1.0-1", "amd64").build(&p.fixtures.join(n)))
        .collect();
    let mut cmds: Vec<Vec<String>> = debs.iter().map(|d| inc("trixie", d)).collect();
    cmds.extend([
        s(&["--export=never", "removematched", "trixie", "lib*"]),
        s(&["--export=never", "removematched", "trixie", "nomatch*"]),
        s(&["export", "trixie"]),
        s(&["--export=never", "removematched", "trixie", "*"]),
        s(&["export", "trixie"]),
    ]);
    same_as_reprepro(&p, "rm", &[Dist::new("trixie")], &[], &cmds);
}
