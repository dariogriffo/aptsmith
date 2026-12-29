//! Packages entries and files built by aptsmith equal reprepro's, byte for
//! byte, for the same .deb files.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use aptsmith::{deb, packages, pool};
use common::{Deb, Dist, Pair, Tool};

/// Include `debs` into trixie with reprepro, export, and check every
/// binary-<arch>/Packages against aptsmith's version.
fn check(label: &str, debs: Vec<Deb>) {
    let pair = Pair::new();
    let paths: Vec<PathBuf> = debs
        .iter()
        .map(|d| d.build(&pair.fixtures.join(label)))
        .collect();
    let repo = pair.repo(label, Tool::Reprepro, &[Dist::new("trixie")], &[]);
    let mut args = vec!["--export=never", "-C", "main", "includedeb", "trixie"];
    let strs: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    args.extend(strs.iter().map(String::as_str));
    let o = repo.cmd(&args);
    assert_eq!(o.code, Some(0), "{label}: {o:?}");
    let o = repo.cmd(&["export", "trixie"]);
    assert_eq!(o.code, Some(0), "{label}: {o:?}");

    // aptsmith: one entry per package per architecture ("all" goes to each).
    let mut per_arch: BTreeMap<&str, Vec<(String, String)>> = BTreeMap::new();
    for arch in ["amd64", "arm64"] {
        per_arch.insert(arch, Vec::new());
    }
    for p in &paths {
        let d = deb::read(p).unwrap();
        let key = pool::file_key(
            "main",
            d.source(),
            &pool::binary_file_name(d.package(), d.version(), d.architecture()),
        );
        let e = packages::entry_for(&d, &key);
        for (arch, list) in per_arch.iter_mut() {
            if d.architecture() == "all" || d.architecture() == *arch {
                list.push((d.package().to_string(), e.clone()));
            }
        }
    }
    for (arch, list) in &per_arch {
        let ours = packages::file(list.iter().map(|(n, e)| (n.as_str(), e.as_str())));
        let theirs = fs::read_to_string(
            repo.outdir()
                .join(format!("dists/trixie/main/binary-{arch}/Packages")),
        )
        .unwrap();
        assert_eq!(
            list.is_empty(),
            theirs.is_empty(),
            "{label} {arch}: {theirs}"
        );
        assert_eq!(ours, theirs, "{label} {arch}");
    }
}

#[test]
fn one_package() {
    check("one", vec![Deb::new("hello", "1.0-1~griffo", "amd64")]);
}

#[test]
fn many_packages_sorted() {
    check(
        "many",
        vec![
            Deb::new("zed", "1.0-1", "amd64"),
            Deb::new("a-b", "2.0-1", "amd64"),
            Deb::new("a", "1.0-1", "amd64"),
            Deb::new("a+b", "1.0-1", "amd64"),
            Deb::new("0ad", "1.0-1", "amd64"),
            Deb::new("libfoo1", "1.0-1", "amd64"),
        ],
    );
}

#[test]
fn description_and_relations() {
    let mut d = Deb::new("rich", "2:3.4-5~trixie", "amd64")
        .field("Installed-Size", "6040")
        .field("Depends", "libc6 (>= 2.36), libasound2t64 | libasound2")
        .field("Recommends", "ffmpeg")
        .field("Multi-Arch", "foreign")
        .field("Built-Using", "golang-1.27 (= 1.27.0-1)")
        .field("Provides", "rich-tool (= 3.4)")
        .field("Homepage", "https://example.invalid/");
    d.description = "short line\n Long text, line one.\n .\n Line two after a gap.".into();
    d.source = Some("rich-src (3.4-5)".into());
    check("rich", vec![d]);
}

#[test]
fn arch_all_and_arm64_only() {
    check(
        "archs",
        vec![
            Deb::new("everywhere", "1.0-1", "all"),
            Deb::new("armonly", "1.0-1", "arm64"),
        ],
    );
}

#[test]
fn control_written_in_odd_ways() {
    // Fields before Package, lower-case names, comments, CRLF, spaces after
    // values, no space after a colon, no Description last.
    let mut a = Deb::new("odd", "1.0-1", "amd64");
    a.raw_control = Some(
        "# leading comment\r\nSource: odd\r\nsection: utils\r\nPriority:optional\r\nMaintainer: T <t@i>  \r\n\
         package: odd\r\nVersion: 1.0-1\r\nArchitecture: amd64\r\nDescription: x\r\n more\r\nHomepage: h\r\n\r\n"
            .into(),
    );
    let mut b = Deb::new("cliamp-like", "3.1.0-1~griffo", "amd64");
    b.raw_control = Some(
        "Source: cliamp-like\nSection: sound\nPriority: optional\nMaintainer: T <t@i>\n\
         Homepage: https://example.invalid\nPackage: cliamp-like\nVersion: 3.1.0-1~griffo\n\
         Architecture: amd64\nDepends: libc6 (>= 2.34)\nDescription: retro player\n It plays.\n"
            .into(),
    );
    check("odd", vec![a, b]);
}

#[test]
fn every_member_compression() {
    let mut v = Vec::new();
    for z in ["gzip", "xz", "zstd", "none"] {
        let mut d = Deb::new(&format!("z-{z}"), "1.0-1", "amd64");
        d.compression = z.into();
        v.push(d);
    }
    check("comp", v);
}
