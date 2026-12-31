//! reprepro's defaults, for setups that do not spell everything out the way
//! deb.griffo.io does: no `Tracking:`, no `DscIndices:`, no `-C` with one
//! component, and no `--export=never` (reprepro exports what changed).

mod common;

use common::{Deb, Dist, Pair, Src, same_as_reprepro};

fn args(a: &[&str], files: &[&std::path::Path]) -> Vec<String> {
    let mut v: Vec<String> = a.iter().map(|s| s.to_string()).collect();
    v.extend(files.iter().map(|p| p.to_string_lossy().into_owned()));
    v
}

#[test]
fn no_tracking_no_dscindices() {
    let p = Pair::new();
    let a = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures);
    let s = Src::new("s", "1.0-1").build(&p.fixtures.join("s"));
    let sb = {
        let mut d = Deb::new("s", "1.0-1", "arm64");
        d.source = Some("s".into());
        d.build(&p.fixtures.join("sb"))
    };
    same_as_reprepro(
        &p,
        "plain",
        &[Dist::new("trixie").plain()],
        &[],
        &[
            args(
                &["--export=never", "-C", "main", "includedeb", "trixie"],
                &[&a, &sb],
            ),
            args(
                &["--export=never", "-C", "main", "includedsc", "trixie"],
                &[&s],
            ),
            vec!["export".into(), "trixie".into()],
            args(&["--export=never", "removesrc", "trixie", "s"], &[]),
            args(&["--export=never", "removesrc", "trixie", "nothing"], &[]),
            vec!["export".into(), "trixie".into()],
        ],
    );
}

#[test]
fn component_guessed_when_there_is_one() {
    let p = Pair::new();
    let a = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures);
    let s = Src::new("s", "1.0-1").build(&p.fixtures.join("s"));
    for dist in [Dist::new("trixie"), Dist::new("trixie").plain()] {
        same_as_reprepro(
            &p,
            &format!("guess-{}", dist.tracking.is_some()),
            &[dist],
            &[],
            &[
                args(&["--export=never", "includedeb", "trixie"], &[&a]),
                args(&["--export=never", "includedsc", "trixie"], &[&s]),
                vec!["export".into(), "trixie".into()],
            ],
        );
    }
}

#[test]
fn exports_what_changed() {
    let p = Pair::new();
    let v1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("1"));
    let v2 = Deb::new("a", "2.0-1", "amd64").build(&p.fixtures.join("2"));
    let b = Deb::new("b", "1.0-1", "all").build(&p.fixtures.join("b"));
    let s = Src::new("s", "1.0-1").build(&p.fixtures.join("s"));
    for (label, dists) in [
        ("export", vec![Dist::new("trixie"), Dist::new("sid")]),
        (
            "export-plain",
            vec![Dist::new("trixie").plain(), Dist::new("sid").plain()],
        ),
    ] {
        same_as_reprepro(
            &p,
            label,
            &dists,
            &[],
            &[
                // Only trixie changes: sid is not exported.
                args(&["includedeb", "trixie"], &[&v1]),
                // Nothing changes (older): nothing is exported.
                args(&["-C", "main", "includedeb", "trixie"], &[&v1]),
                args(&["--export=changed", "includedeb", "sid"], &[&v2, &b]),
                args(&["includedsc", "trixie"], &[&s]),
                args(&["removesrc", "trixie", "s"], &[]),
                args(&["removesrc", "trixie", "nothing"], &[]),
                args(&["removematched", "sid", "b*"], &[]),
            ],
        );
    }
}

#[test]
fn export_after_an_error() {
    let p = Pair::new();
    let good = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("good"));
    let mut wrong = Deb::new("w", "1.0-1", "i386");
    wrong.section = Some("utils".into());
    let wrong = wrong.build(&p.fixtures.join("wrong"));
    same_as_reprepro(
        &p,
        "error",
        &[Dist::new("trixie").plain()],
        &[],
        &[args(&["includedeb", "trixie"], &[&good, &wrong])],
    );
}

#[test]
fn dscindices_with_uncompressed_sources() {
    let p = Pair::new();
    let s = Src::new("s", "1.0-1").build(&p.fixtures.join("s"));
    let mut d = Dist::new("trixie");
    d.dsc_indices = Some("Sources Release . .gz".into());
    same_as_reprepro(
        &p,
        "plain-sources",
        &[d],
        &[],
        &[
            args(
                &["--export=never", "-C", "main", "includedsc", "trixie"],
                &[&s],
            ),
            vec!["export".into(), "trixie".into()],
        ],
    );
}
