//! Reading .deb files: every control.tar compression, checksums, and the
//! refusals, each checked against what reprepro prints and returns.

mod common;

use std::path::Path;
use std::process::Command;

use aptsmith::deb;
use common::{Deb, Dist, Pair, Tool, run};

fn dpkg_field(path: &Path, field: &str) -> String {
    let out = run(Command::new("dpkg-deb").arg("-f").arg(path).arg(field));
    String::from_utf8(out.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

#[test]
fn every_compression() {
    let pair = Pair::new();
    for z in ["gzip", "xz", "zstd", "none"] {
        let mut d = Deb::new(&format!("comp-{z}"), "1.0-1~griffo", "amd64");
        d.compression = z.into();
        d = d.field("Depends", "libc6 (>= 2.36), foo | bar");
        let path = d.build(&pair.fixtures.join(z));
        let got = deb::read(&path).unwrap_or_else(|e| panic!("{z}: {e}"));
        assert_eq!(got.package(), format!("comp-{z}"));
        assert_eq!(got.version(), "1.0-1~griffo");
        assert_eq!(got.architecture(), "amd64");
        assert_eq!(
            got.control.get("Depends"),
            Some("libc6 (>= 2.36), foo | bar")
        );
        assert_eq!(
            got.control.get("Description"),
            Some(dpkg_field(&path, "Description").as_str())
        );
        let sha = run(Command::new("sha256sum").arg(&path)).stdout;
        let sha = String::from_utf8(sha).unwrap();
        assert_eq!(got.checksums.sha256, sha.split_whitespace().next().unwrap());
        assert_eq!(got.checksums.size, std::fs::metadata(&path).unwrap().len());
    }
}

#[test]
fn source_field() {
    let pair = Pair::new();
    let mut d = Deb::new("bin", "1.0-1+b1", "amd64");
    d.source = Some("src (1.0-1)".into());
    let got = deb::read(&d.build(&pair.fixtures)).unwrap();
    assert_eq!((got.source(), got.source_version()), ("src", "1.0-1"));
    let got = deb::read(&Deb::new("plain", "2.0", "all").build(&pair.fixtures)).unwrap();
    assert_eq!((got.source(), got.source_version()), ("plain", "2.0"));
}

/// Each bad package: our error message must appear in reprepro's output and
/// the exit codes must match.
#[test]
fn refusals_match_reprepro() {
    let pair = Pair::new();
    let ctl = |fields: &str| -> Deb {
        let mut d = Deb::new("x", "1.0-1", "amd64");
        d.raw_control = Some(fields.to_string());
        d
    };
    const BASE: &str = "Package: ok\nVersion: 1.0-1\nArchitecture: amd64\nMaintainer: T <t@i>\n\
                        Section: utils\nPriority: optional\nDescription: x\n";
    let drop = |f: &str| {
        BASE.lines()
            .filter(|l| !l.starts_with(f))
            .map(|l| format!("{l}\n"))
            .collect::<String>()
    };
    let cases: Vec<(&str, Deb)> = vec![
        ("nosection", ctl(&drop("Section:"))),
        ("nopriority", ctl(&drop("Priority:"))),
        ("nopackage", ctl(&drop("Package:"))),
        ("noversion", ctl(&drop("Version:"))),
        ("noarch", ctl(&drop("Architecture:"))),
        ("nomaint", ctl(&drop("Maintainer:"))),
        ("nodesc", ctl(&drop("Description:"))),
        ("upper", ctl(&BASE.replace("Package: ok", "Package: UPPER"))),
        ("dot", ctl(&BASE.replace("Package: ok", "Package: .dot"))),
        (
            "underscore",
            ctl(&BASE.replace("Package: ok", "Package: a_b")),
        ),
        (
            "spacever",
            ctl(&BASE.replace("Version: 1.0-1", "Version: 1.0 -1")),
        ),
    ];
    let repo = pair.repo("r", Tool::Reprepro, &[Dist::new("trixie")], &[]);
    let check = |label: &str, path: &Path| {
        let ours = deb::read(path).expect_err(label);
        let o = repo.cmd(&[
            "--export=never",
            "-C",
            "main",
            "includedeb",
            "trixie",
            path.to_str().unwrap(),
        ]);
        let theirs = format!("{}{}", o.stdout, o.stderr);
        assert!(
            theirs.contains(&ours.to_string()),
            "{label}: ours {ours:?}\nreprepro: {theirs}"
        );
        assert_eq!(o.code, Some(ours.exit_code()), "{label}: {theirs}");
    };
    for (label, d) in cases {
        let path = d.build(&pair.fixtures.join(label));
        check(label, &path);
    }
    // Not an ar archive.
    let junk = pair.fixtures.join("junk.deb");
    std::fs::write(&junk, "garbage\n").unwrap();
    check("junk", &junk);
    // An ar archive without control.tar.
    let dir = pair.fixtures.join("noctl");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("debian-binary"), "2.0\n").unwrap();
    run(Command::new("ar")
        .current_dir(&dir)
        .args(["rc", "noctl.deb", "debian-binary"]));
    check("noctl", &dir.join("noctl.deb"));
}

/// Packages reprepro takes, maybe with a warning, must read cleanly.
#[test]
fn accepted_oddities() {
    let pair = Pair::new();
    for (label, version, arch) in [
        ("letter", "a1.0", "amd64"),
        ("colons", "1:2:3-1", "amd64"),
        ("all", "1.0-1", "all"),
    ] {
        let d = Deb::new(label, version, arch).build(&pair.fixtures.join(label));
        let got = deb::read(&d).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(got.version(), version);
    }
}

/// Every staged .deb of the real mirror reads, and matches dpkg-deb. Runs
/// only when APTSMITH_REAL_DEBS names a directory to search.
#[test]
fn real_staged_debs() {
    let Ok(dir) = std::env::var("APTSMITH_REAL_DEBS") else {
        eprintln!("APTSMITH_REAL_DEBS not set: skipped");
        return;
    };
    let mut n = 0;
    for e in walkdir::WalkDir::new(&dir).follow_links(true) {
        let e = e.unwrap();
        if e.file_type().is_dir() || !e.path().to_string_lossy().ends_with(".deb") {
            continue;
        }
        let got = deb::read(e.path()).unwrap_or_else(|err| panic!("{}: {err}", e.path().display()));
        for f in [
            "Package",
            "Version",
            "Architecture",
            "Section",
            "Priority",
            "Description",
            "Depends",
        ] {
            assert_eq!(
                got.control.get(f).unwrap_or_default(),
                dpkg_field(e.path(), f),
                "{} {f}",
                e.path().display()
            );
        }
        n += 1;
    }
    assert!(n > 0, "no .deb under {dir}");
    eprintln!("{n} real .deb files checked");
}
