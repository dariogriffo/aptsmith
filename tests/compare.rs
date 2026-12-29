//! The comparator reports each kind of difference, and lets through only what
//! apt does not care about.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use aptsmith::compare::{Kind, Options, Report, Side, compare_trees};
use common::{Deb, Dist, Pair, Src, Tool, run};

/// One real reprepro tree, copied to `left` and `right` for each case.
struct Base {
    pair: Pair,
    tree: PathBuf,
}

fn base() -> Base {
    let pair = Pair::new();
    let deb = Deb::new("hello-fixture", "1.0-1~griffo", "amd64").build(&pair.fixtures);
    let dsc = Src::new("hello-src", "2.0-1").build(&pair.fixtures);
    let repo = pair.repo("base", Tool::Reprepro, &[Dist::new("trixie")], &[]);
    for o in repo.script(&cmds![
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
    ]) {
        assert_eq!(o.code, Some(0), "{o:?}");
    }
    let tree = repo.outdir();
    Base { pair, tree }
}

impl Base {
    fn copies(&self, case: &str) -> (PathBuf, PathBuf) {
        let mut out = Vec::new();
        for side in ["left", "right"] {
            let dst = self.pair.tmp.path().join(case).join(side);
            fs::create_dir_all(dst.parent().unwrap()).unwrap();
            run(Command::new("cp").arg("-a").arg(&self.tree).arg(&dst));
            out.push(dst);
        }
        (out.remove(0), out.remove(0))
    }

    fn compare(&self, l: &Path, r: &Path) -> Report {
        compare_trees(
            l,
            r,
            &Options {
                keyring: self.pair.key.keyring.clone(),
            },
        )
    }

    /// Sign `dir/Release` again into Release.gpg and InRelease.
    fn resign(&self, dir: &Path) {
        self.resign_with(dir, &[]);
    }

    /// Re-sign with extra gpg options (such as a digest algorithm).
    fn resign_with(&self, dir: &Path, extra: &[&str]) {
        let fpr = &self.pair.key.fingerprint;
        let gpg = |args: &[&str]| {
            run(Command::new("gpg")
                .env("GNUPGHOME", &self.pair.key.gnupg_home)
                .current_dir(dir)
                .args(["--batch", "--yes", "--default-key", fpr])
                .args(extra)
                .args(args));
        };
        gpg(&["-abs", "-o", "Release.gpg", "Release"]);
        gpg(&["--clearsign", "-o", "InRelease", "Release"]);
    }
}

fn kinds(r: &Report) -> Vec<(String, Kind)> {
    r.differences
        .iter()
        .map(|d| (d.path.clone(), d.kind.clone()))
        .collect()
}

const PKG: &str = "dists/trixie/main/binary-amd64/Packages";

#[test]
fn comparator_cases() {
    let b = base();

    // Identical copies match.
    let (l, r) = b.copies("same");
    let rep = b.compare(&l, &r);
    assert!(rep.is_empty(), "{rep}");

    // A file in one tree only.
    let (l, r) = b.copies("missing");
    let deb = "pool/main/h/hello-fixture/hello-fixture_1.0-1~griffo_amd64.deb";
    fs::remove_file(r.join(deb)).unwrap();
    assert_eq!(
        kinds(&b.compare(&l, &r)),
        vec![(deb.to_string(), Kind::OnlyIn(Side::Left))]
    );

    // An extra file.
    let (l, r) = b.copies("extra");
    fs::write(r.join("pool/main/extra.bin"), b"x").unwrap();
    assert_eq!(
        kinds(&b.compare(&l, &r)),
        vec![("pool/main/extra.bin".to_string(), Kind::OnlyIn(Side::Right))]
    );

    // Different bytes in a pool file.
    let (l, r) = b.copies("bytes");
    fs::write(r.join(deb), b"not a deb").unwrap();
    assert_eq!(
        kinds(&b.compare(&l, &r)),
        vec![(deb.to_string(), Kind::Bytes)]
    );

    // A text change in Packages comes with a diff. The right tree's Release
    // is redone so only the Packages difference shows.
    let (l, r) = b.copies("text");
    let p = r.join(PKG);
    let t = fs::read_to_string(&p)
        .unwrap()
        .replace("Priority: optional", "Priority: extra");
    fs::write(&p, t).unwrap();
    let k = kinds(&b.compare(&l, &r));
    assert!(
        matches!(&k[0], (path, Kind::Text(d)) if path == PKG && d.contains("+Priority: extra")),
        "{k:?}"
    );

    // Date: alone may differ, once re-signed.
    let (l, r) = b.copies("date");
    let rel = r.join("dists/trixie/Release");
    let t = fs::read_to_string(&rel).unwrap();
    let t: String = t
        .lines()
        .map(|l| {
            if l.starts_with("Date:") {
                "Date: Thu, 01 Jan 2099 00:00:00 UTC"
            } else {
                l
            }
        })
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(&rel, t).unwrap();
    b.resign(&r.join("dists/trixie"));
    assert!(b.compare(&l, &r).is_empty(), "{}", b.compare(&l, &r));

    // Release changed without re-signing: both signatures fail, and the text
    // differs.
    let (l, r) = b.copies("badsig");
    let rel = r.join("dists/trixie/Release");
    let t = fs::read_to_string(&rel)
        .unwrap()
        .replace("Components: main", "Components: main contrib");
    fs::write(&rel, t).unwrap();
    let k = kinds(&b.compare(&l, &r));
    let sig = |file: &str| {
        k.iter().any(|(p, kind)| {
            p == &format!("dists/trixie/{file}") && matches!(kind, Kind::Signature(Side::Right, _))
        })
    };
    assert!(sig("Release.gpg"), "{k:?}");
    assert!(sig("InRelease"), "{k:?}");

    // InRelease that signs some other text, though validly.
    let (l, r) = b.copies("inrelease");
    let d = r.join("dists/trixie");
    fs::write(d.join("Other"), "Suite: other\n").unwrap();
    run(Command::new("gpg")
        .env("GNUPGHOME", &b.pair.key.gnupg_home)
        .current_dir(&d)
        .args(["--batch", "--yes", "--default-key", &b.pair.key.fingerprint])
        .args(["--clearsign", "-o", "InRelease", "Other"]));
    fs::remove_file(d.join("Other")).unwrap();
    let k = kinds(&b.compare(&l, &r));
    assert_eq!(k.len(), 2, "{k:?}");
    assert!(k.iter().all(|(p, kind)| p == "dists/trixie/InRelease"
        && matches!(kind, Kind::Signature(Side::Right, m) if m.contains("signed text is not Release"))));

    // Same text, different gzip bytes: allowed, as long as Release lists the
    // new file correctly (redone and re-signed here).
    // A SHA-1 signature verifies with gpgv but not with sqv's policy, and
    // the comparator must say so: the policy check really runs.
    let (l, r) = b.copies("sha1");
    b.resign_with(&r.join("dists/trixie"), &["--digest-algo", "SHA1"]);
    let rep = b.compare(&l, &r);
    assert!(
        rep.differences
            .iter()
            .any(|d| matches!(&d.kind, Kind::Signature(Side::Right, m) if m.contains("sqv"))),
        "{rep}"
    );

    let (l, r) = b.copies("gzip");
    let gz = r.join(format!("{PKG}.gz"));
    run(Command::new("bash").arg("-c").arg(format!(
        "gzip -1 -c {p} > {gz}",
        p = r.join(PKG).display(),
        gz = gz.display()
    )));
    fix_release(&r.join("dists/trixie"));
    b.resign(&r.join("dists/trixie"));
    let rep = b.compare(&l, &r);
    // The new Packages.gz hashes in Release are masked; nothing differs.
    assert!(rep.is_empty(), "{rep}");

    // But a Release listing wrong hashes for a .gz is caught in that tree.
    let (l, r) = b.copies("gzlist");
    let gz = r.join(format!("{PKG}.gz"));
    run(Command::new("bash").arg("-c").arg(format!(
        "gzip -1 -c {p} > {gz}",
        p = r.join(PKG).display(),
        gz = gz.display()
    )));
    let k = kinds(&b.compare(&l, &r));
    assert!(
        k.iter().any(|(p, kind)| p == &format!("{PKG}.gz")
            && matches!(kind, Kind::ReleaseList(Side::Right, _))),
        "{k:?}"
    );

    // Different gzip text.
    let (l, r) = b.copies("gztext");
    run(Command::new("bash").arg("-c").arg(format!(
        "echo 'Package: other' | gzip -n > {}",
        r.join(format!("{PKG}.gz")).display()
    )));
    let k = kinds(&b.compare(&l, &r));
    assert!(
        k.iter()
            .any(|(p, kind)| p == &format!("{PKG}.gz") && matches!(kind, Kind::Decompressed(_))),
        "{k:?}"
    );
    // …and the Release list no longer matches that file.
    assert!(
        k.iter().any(|(p, kind)| p == &format!("{PKG}.gz")
            && matches!(kind, Kind::ReleaseList(Side::Right, _))),
        "{k:?}"
    );

    // A symlink against a file.
    let (l, r) = b.copies("link");
    let f = r.join("pool/main/h/hello-src/hello-src_2.0-1.dsc");
    fs::remove_file(&f).unwrap();
    std::os::unix::fs::symlink("elsewhere", &f).unwrap();
    let k = kinds(&b.compare(&l, &r));
    assert_eq!(
        k,
        vec![(
            "pool/main/h/hello-src/hello-src_2.0-1.dsc".to_string(),
            Kind::TypeDiffers
        )]
    );
}

/// Rewrite the size and hash lines of `dir/Release` to match the files.
fn fix_release(dir: &Path) {
    use sha2::Digest;
    let rel = dir.join("Release");
    let t = fs::read_to_string(&rel).unwrap();
    let mut algo = String::new();
    let mut out = String::new();
    for line in t.lines() {
        if let Some(rest) = line.strip_prefix(' ') {
            let f: Vec<&str> = rest.split_whitespace().collect();
            match fs::read(dir.join(f[2])) {
                Ok(b) => {
                    let h = match algo.as_str() {
                        "MD5Sum" => hex::encode(md5::Md5::digest(&b)),
                        "SHA1" => hex::encode(sha1::Sha1::digest(&b)),
                        _ => hex::encode(sha2::Sha256::digest(&b)),
                    };
                    out.push_str(&format!(" {h} {} {}\n", b.len(), f[2]));
                }
                Err(_) => out.push_str(&format!("{line}\n")),
            }
        } else {
            algo = line.trim_end_matches(':').to_string();
            out.push_str(&format!("{line}\n"));
        }
    }
    fs::write(rel, out).unwrap();
}
