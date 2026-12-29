//! The main and free lanes: two base directories in one run, under one
//! root, never touching each other. Each lane must match reprepro's.

mod common;

use std::path::Path;

use common::{Deb, Dist, Pair, Repo, Src, Tool, normalized};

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

#[test]
fn two_lanes_in_one_run() {
    let p = Pair::new();
    let a1 = Deb::new("a", "1.0-1", "amd64").build(&p.fixtures.join("a1"));
    let a2 = Deb::new("a", "2.0-1", "amd64").build(&p.fixtures.join("a2"));
    let f1 = Deb::new("freebie", "1.0-1", "all").build(&p.fixtures.join("f1"));
    let src = Src::new("a", "1.0-1").build(&p.fixtures.join("s"));
    let main_dists = [Dist::new("trixie"), Dist::new("sid")];
    let mut free_trixie = Dist::new("trixie");
    free_trixie.description = "Free lane of deb.griffo.io".into();
    let free_dists = [free_trixie];

    // (lane, command): 0 = main, 1 = free. The same codename and the same
    // file go into both lanes; each lane keeps its own copy and state.
    let steps: Vec<(usize, Vec<String>)> = vec![
        (0, inc("trixie", &a1)),
        (1, inc("trixie", &a1)),
        (1, inc("trixie", &f1)),
        (0, dsc("trixie", &src)),
        (0, inc("sid", &a1)),
        (0, s(&["export"])),
        (1, s(&["export"])),
        // Upgrades in the main lane only.
        (0, inc("trixie", &a2)),
        (0, inc("sid", &a2)),
        (0, s(&["export"])),
        // Removal in the free lane only.
        (
            1,
            s(&["--export=never", "removematched", "trixie", "freebie"]),
        ),
        (1, s(&["export", "trixie"])),
    ];

    let lanes = |tool: Tool, root: &str| -> [Repo; 2] {
        let r = p.tmp.path().join(root);
        [
            Repo::create_lane(&r, "reprepro", "apt", tool, &p.key, &main_dists, &[]),
            Repo::create_lane(
                &r,
                "reprepro-free",
                "apt-free",
                tool,
                &p.key,
                &free_dists,
                &[],
            ),
        ]
    };
    let rr = lanes(Tool::Reprepro, "rr");
    let ap = lanes(Tool::Aptsmith, "ap");
    for (lane, c) in &steps {
        let args: Vec<&str> = c.iter().map(String::as_str).collect();
        let (x, y) = (rr[*lane].cmd(&args), ap[*lane].cmd(&args));
        assert_eq!(
            (x.code, normalized(&x, &rr[*lane].root)),
            (y.code, normalized(&y, &ap[*lane].root)),
            "lane {lane}: {c:?}\nreprepro: {x:?}\naptsmith: {y:?}"
        );
    }
    for lane in 0..2 {
        let report = aptsmith::compare::compare_trees(
            &rr[lane].outdir(),
            &ap[lane].outdir(),
            &aptsmith::compare::Options {
                keyring: p.key.keyring.clone(),
            },
        );
        assert!(report.is_empty(), "lane {lane}: {report}");
    }
    // The free lane still has its own copy of a_1.0-1, though the main lane
    // dropped it; freebie lived and went only in the free lane.
    let ap_root = p.tmp.path().join("ap");
    assert!(!ap_root.join("apt/pool/main/a/a/a_1.0-1_amd64.deb").exists());
    assert!(
        ap_root
            .join("apt-free/pool/main/a/a/a_1.0-1_amd64.deb")
            .exists()
    );
    assert!(!ap_root.join("apt/pool/main/f").exists());
    assert!(!ap_root.join("apt-free/pool/main/f").exists());
    // Each lane's state lives in its own db/.
    assert!(ap_root.join("reprepro/db/aptsmith-state.json").exists());
    assert!(
        ap_root
            .join("reprepro-free/db/aptsmith-state.json")
            .exists()
    );
}
