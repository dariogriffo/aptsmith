//! The mirror's own generate_index.sh, run with reprepro and then with
//! aptsmith installed under the name `reprepro`: the only change. Real conf
//! (9 suites, 5 aliases, free lane), staged files laid out as the mirror
//! stages them, three runs. Exit status, recorded failures and both trees
//! must match; the log text may differ.

mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Deb, Pair, Src, TestKey, run};

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/mirror");
const REAL_KEY: &str = "EA0F721D231FDD3A0A17B9AC7808B4DD62C41256";
const DISTS: [&str; 9] = [
    "bookworm", "trixie", "forky", "sid", "jammy", "noble", "questing", "resolute", "stonking",
];

/// A mirror root: conf with the test key, the script, empty output dirs.
fn mirror(root: &Path, key: &TestKey) {
    for lane in ["reprepro", "reprepro-free"] {
        let conf = root.join(lane).join("conf");
        fs::create_dir_all(&conf).unwrap();
        for f in fs::read_dir(Path::new(DATA).join(lane).join("conf")).unwrap() {
            let f = f.unwrap();
            let text = fs::read_to_string(f.path())
                .unwrap()
                .replace(REAL_KEY, &key.fingerprint);
            fs::write(conf.join(f.file_name()), text).unwrap();
        }
    }
    let script = fs::read_to_string(Path::new(DATA).join("generate_index.sh"))
        .unwrap()
        .replace(REAL_KEY, &key.fingerprint);
    fs::write(root.join("generate_index.sh"), script).unwrap();
    fs::create_dir_all(root.join("apt")).unwrap();
}

/// Run the script in `root`, with `bin` first on PATH.
fn generate(root: &Path, bin: Option<&Path>, key: &TestKey) -> (Option<i32>, Vec<String>, String) {
    let path = std::env::var("PATH").unwrap();
    let path = match bin {
        Some(b) => format!("{}:{path}", b.display()),
        None => path,
    };
    // Both streams into one pipe, as in the mirror's logs, so the order of
    // lines between them is compared too.
    let out = Command::new("bash")
        .args(["-c", "bash generate_index.sh 2>&1"])
        .current_dir(root)
        .env("PATH", path)
        .env("GNUPGHOME", &key.gnupg_home)
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    let r = root.to_string_lossy();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = text
        .lines()
        .map(|l| l.replace(r.as_ref(), "<root>"))
        .collect();
    let failures = fs::read_to_string(root.join(".index-failures"))
        .unwrap_or_default()
        .replace(r.as_ref(), "<root>");
    (out.status.code(), lines, failures)
}

/// Copy a built file into `dir`, returning the new path.
fn put(file: &Path, dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let to = dir.join(file.file_name().unwrap());
    fs::copy(file, &to).unwrap();
    to
}

/// Copy a built source package (.dsc and the files next to it) into `dir`.
fn put_source(dsc: &Path, dir: &Path) {
    let from = dsc.parent().unwrap();
    for e in fs::read_dir(from).unwrap() {
        let p = e.unwrap().path();
        if p.is_file() {
            put(&p, dir);
        }
    }
}

/// Link `target` (relative) as `link`.
fn link(target: &str, linkp: &Path) {
    fs::create_dir_all(linkp.parent().unwrap()).unwrap();
    let _ = fs::remove_file(linkp);
    symlink(target, linkp).unwrap();
}

/// Builds every fixture once.
struct Fixtures {
    tool: PathBuf,
    a_trixie_1: PathBuf,
    a_trixie_2: PathBuf,
    a_sid: PathBuf,
    a_sid_other: PathBuf,
    src_trixie: PathBuf,
    go27: (PathBuf, PathBuf),
    go28: (PathBuf, PathBuf),
    freebie: PathBuf,
}

fn fixtures(p: &Pair) -> Fixtures {
    let f = &p.fixtures;
    let golang = |minor: u32| {
        let name = format!("golang-1.{minor}");
        let v = format!("1.{minor}.1-1~griffo");
        let mut s = Src::new(&name, &v);
        s.binaries = vec![(format!("{name}-go"), "any".into())];
        let mut d = Deb::new(&format!("{name}-go"), &v, "amd64");
        d.source = Some(name.clone());
        (
            s.build(&f.join(format!("{name}-src"))),
            d.build(&f.join(&name)),
        )
    };
    let mut other = Deb::new("a", "1.0-1~sid", "amd64");
    other.files = vec![("usr/share/doc/a/OTHER".into(), "x\n".into())];
    Fixtures {
        tool: Deb::new("tool", "1.0-1~griffo", "all").build(&f.join("tool")),
        a_trixie_1: Deb::new("a", "1.0-1~trixie", "amd64").build(&f.join("at1")),
        a_trixie_2: Deb::new("a", "2.0-1~trixie", "amd64").build(&f.join("at2")),
        a_sid: Deb::new("a", "1.0-1~sid", "amd64").build(&f.join("as")),
        a_sid_other: other.build(&f.join("aso")),
        src_trixie: Src::new("a", "1.0-1~trixie").build(&f.join("srct")),
        go27: golang(27),
        go28: golang(28),
        freebie: Deb::new("freebie", "1.0-1", "all").build(&f.join("free")),
    }
}

/// Stage files for run `n` into `root`, the way the mirror's download
/// scripts leave them.
fn stage(root: &Path, x: &Fixtures, n: u32) {
    let deb = root.join("deb");
    let src = root.join("src");
    if n == 1 {
        // A dist-agnostic package: one file in deb/common, linked per suite.
        put(&x.tool, &deb.join("common"));
        for d in DISTS {
            link(
                &format!(
                    "../common/{}",
                    x.tool.file_name().unwrap().to_string_lossy()
                ),
                &deb.join(d).join(x.tool.file_name().unwrap()),
            );
        }
        put(&x.a_trixie_1, &deb.join("trixie"));
        put(&x.a_sid, &deb.join("sid"));
        // A per-suite source (src/*~trixie.dsc) ...
        put_source(&x.src_trixie, &src);
        // ... and a dist-agnostic one (src/<dist>/*.dsc -> src/common).
        put_source(&x.go27.0, &src.join("common"));
        let dsc = x.go27.0.file_name().unwrap().to_string_lossy().into_owned();
        link(&format!("../common/{dsc}"), &src.join("trixie").join(&dsc));
        put(&x.go27.1, &deb.join("trixie"));
        // Free lane.
        put(&x.freebie, &root.join("free/deb/trixie"));
    }
    if n == 3 {
        // Upgrade, Go series change, and a different file under a pool path
        // that is already taken (fails, and the script reports it).
        fs::remove_file(deb.join("trixie").join(x.a_trixie_1.file_name().unwrap())).unwrap();
        put(&x.a_trixie_2, &deb.join("trixie"));
        let dsc27 = x.go27.0.file_name().unwrap();
        fs::remove_file(src.join("trixie").join(dsc27)).unwrap();
        fs::remove_file(deb.join("trixie").join(x.go27.1.file_name().unwrap())).unwrap();
        put_source(&x.go28.0, &src.join("common"));
        let dsc = x.go28.0.file_name().unwrap().to_string_lossy().into_owned();
        link(&format!("../common/{dsc}"), &src.join("trixie").join(&dsc));
        put(&x.go28.1, &deb.join("trixie"));
        fs::remove_file(deb.join("sid").join(x.a_sid.file_name().unwrap())).unwrap();
        put(&x.a_sid_other, &deb.join("sid"));
    }
}

#[test]
fn generate_index_with_each_binary() {
    let p = Pair::new();
    let x = fixtures(&p);
    let rr = p.tmp.path().join("mirror-reprepro");
    let ap = p.tmp.path().join("mirror-aptsmith");
    let bin = p.tmp.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    symlink(env!("CARGO_BIN_EXE_aptsmith"), bin.join("reprepro")).unwrap();
    for root in [&rr, &ap] {
        mirror(root, &p.key);
    }
    let mut expect_fail = false;
    for n in 1..=3 {
        for root in [&rr, &ap] {
            stage(root, &x, n);
        }
        let a = generate(&rr, None, &p.key);
        let b = generate(&ap, Some(&bin), &p.key);
        // Logs may differ; exit status and recorded failures may not.
        assert_eq!(
            (a.0, &a.2),
            (b.0, &b.2),
            "run {n}\nreprepro: {:?}\naptsmith: {:?}",
            a.1,
            b.1
        );
        if n == 3 {
            expect_fail = a.0 == Some(1) && a.2.contains("FAILED main includedeb sid");
        } else {
            assert_eq!(a.0, Some(0), "run {n}: {:?}", a.1);
        }
        for out in ["apt", "apt-free"] {
            let report = aptsmith::compare::compare_trees(
                &rr.join(out),
                &ap.join(out),
                &aptsmith::compare::Options {
                    keyring: p.key.keyring.clone(),
                },
            );
            assert!(report.is_empty(), "run {n}, {out}: {report}");
        }
    }
    assert!(expect_fail, "run 3 must report the refused file");
    // Run 3 retired golang-1.27 everywhere it was, and the alias forky
    // feeds (kali-rolling) is complete: spot checks on the aptsmith tree.
    let sources = |d: &str| {
        let gz = fs::read(ap.join(format!("apt/dists/{d}/main/source/Sources.gz"))).unwrap();
        let mut s = String::new();
        use std::io::Read;
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut s)
            .unwrap();
        s
    };
    assert!(sources("trixie").contains("Package: golang-1.28\n"));
    assert!(!sources("trixie").contains("golang-1.27"));
    let _ = run;
}
