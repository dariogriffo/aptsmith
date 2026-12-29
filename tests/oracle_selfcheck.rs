//! The oracle must be repeatable: two reprepro runs on the same input give
//! trees the comparator calls equal. If this fails, the comparison rules miss
//! something reprepro changes from run to run.

mod common;

use aptsmith::compare::{Options, compare_trees};
use common::{Deb, Dist, Pair, Src, Tool};

#[test]
fn two_reprepro_runs_match() {
    let pair = Pair::new();
    let deb = Deb::new("hello-fixture", "1.0-1~griffo", "amd64").build(&pair.fixtures);
    let dsc = Src::new("hello-src", "2.0-1").build(&pair.fixtures);
    let dists = [Dist::new("trixie")];
    let script = cmds![
        [
            "--export=never",
            "-C",
            "main",
            "includedeb",
            "trixie",
            deb.to_str().unwrap()
        ],
        [
            "--export=never",
            "-C",
            "main",
            "includedsc",
            "trixie",
            dsc.to_str().unwrap()
        ],
        ["export", "trixie"],
    ];
    let mut outs = Vec::new();
    for label in ["one", "two"] {
        if label == "two" {
            // Make sure the two Date: lines differ.
            std::thread::sleep(std::time::Duration::from_millis(1100));
        }
        let repo = pair.repo(label, Tool::Reprepro, &dists, &[]);
        for o in repo.script(&script) {
            assert_eq!(
                o.code,
                Some(0),
                "{:?} failed:\n{}{}",
                o.args,
                o.stdout,
                o.stderr
            );
        }
        outs.push(repo.outdir());
    }
    let date = |d: &std::path::Path| {
        std::fs::read_to_string(d.join("dists/trixie/Release"))
            .unwrap()
            .lines()
            .find(|l| l.starts_with("Date:"))
            .unwrap()
            .to_string()
    };
    assert_ne!(
        date(&outs[0]),
        date(&outs[1]),
        "the two runs must differ in Date:"
    );
    let report = compare_trees(
        &outs[0],
        &outs[1],
        &Options {
            keyring: pair.key.keyring.clone(),
        },
    );
    assert!(report.is_empty(), "{report}");
    // The trees hold what the scenario put in.
    let packages =
        std::fs::read_to_string(outs[0].join("dists/trixie/main/binary-amd64/Packages")).unwrap();
    assert!(packages.contains("Package: hello-fixture\n"), "{packages}");
    let sources = outs[0].join("dists/trixie/main/source/Sources.gz");
    assert!(sources.exists());
}
