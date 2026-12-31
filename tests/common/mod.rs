//! Oracle harness shared by the integration tests.
//!
//! A test describes fixture packages, a `conf/` and a list of commands. The
//! same commands run against reprepro (the oracle) and aptsmith, each in its
//! own directory laid out the way the mirror lays it out:
//!
//! ```text
//! <root>/reprepro/conf   --confdir
//! <root>/reprepro/db     --dbdir
//! <root>/apt             working directory: dists/ and pool/ land here
//! ```
//!
//! Every test makes its own throwaway signing key in a temporary GnuPG home.
//! The production key is never touched.

#![allow(dead_code)]

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A fixed timestamp for every file the fixtures create, so a fixture built
/// twice is the same bytes.
const EPOCH: &str = "1700000000";

/// Run a command and panic with its output when it fails.
pub fn run(cmd: &mut Command) -> std::process::Output {
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("cannot run {cmd:?}: {e}"));
    if !out.status.success() {
        panic!(
            "{cmd:?} failed ({})\nstdout:\n{}\nstderr:\n{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    out
}

// ---------------------------------------------------------------- signing key

/// A throwaway OpenPGP key in its own GnuPG home.
pub struct TestKey {
    pub gnupg_home: PathBuf,
    pub fingerprint: String,
    /// Public key, binary, for `gpgv --keyring` and `sqv --keyring`.
    pub keyring: PathBuf,
}

impl TestKey {
    pub fn new(dir: &Path) -> TestKey {
        let home = dir.join("gnupg");
        fs::create_dir_all(&home).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
        }
        run(Command::new("gpg")
            .env("GNUPGHOME", &home)
            .args(["--batch", "--quiet", "--passphrase", "", "--quick-gen-key"])
            .args([
                "aptsmith test key <test@invalid>",
                "ed25519",
                "sign",
                "never",
            ]));
        let out = run(Command::new("gpg").env("GNUPGHOME", &home).args([
            "--batch",
            "--with-colons",
            "--list-keys",
        ]));
        let fingerprint = String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .find_map(|l| {
                l.strip_prefix("fpr:")
                    .map(|r| r.trim_matches(':').to_string())
            })
            .expect("no fingerprint");
        let keyring = dir.join("test-key.gpg");
        let out = run(Command::new("gpg").env("GNUPGHOME", &home).args([
            "--batch",
            "--export",
            &fingerprint,
        ]));
        fs::write(&keyring, out.stdout).unwrap();
        TestKey {
            gnupg_home: home,
            fingerprint,
            keyring,
        }
    }
}

// ------------------------------------------------------------------ fixtures

/// A binary package to build with dpkg-deb.
#[derive(Clone, Debug)]
pub struct Deb {
    pub name: String,
    pub version: String,
    pub arch: String,
    /// `None` leaves the field out (reprepro refuses such a package).
    pub section: Option<String>,
    pub priority: Option<String>,
    pub source: Option<String>,
    /// Extra control fields, in order, written after the standard ones.
    pub fields: Vec<(String, String)>,
    pub description: String,
    /// Files in the package: path (no leading slash) and content.
    pub files: Vec<(String, String)>,
    /// `-Z` value for dpkg-deb: gzip, xz, zstd or none.
    pub compression: String,
    /// Use this control file as is, unchecked by dpkg-deb, instead of one
    /// made from the fields above (for packages reprepro must refuse).
    pub raw_control: Option<String>,
}

impl Deb {
    pub fn new(name: &str, version: &str, arch: &str) -> Deb {
        Deb {
            name: name.into(),
            version: version.into(),
            arch: arch.into(),
            section: Some("utils".into()),
            priority: Some("optional".into()),
            source: None,
            fields: Vec::new(),
            description: format!("{name} fixture\n This package exists only for tests."),
            files: vec![(
                format!("usr/share/doc/{name}/README"),
                format!("{name} {version}\n"),
            )],
            compression: "xz".into(),
            raw_control: None,
        }
    }

    pub fn field(mut self, k: &str, v: &str) -> Deb {
        self.fields.push((k.into(), v.into()));
        self
    }

    pub fn file_name(&self) -> String {
        let v = self
            .version
            .split_once(':')
            .map_or(self.version.as_str(), |(_, v)| v);
        format!("{}_{}_{}.deb", self.name, v, self.arch)
    }

    /// Build the package into `out_dir` and return its path.
    pub fn build(&self, out_dir: &Path) -> PathBuf {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        fs::create_dir_all(r.join("DEBIAN")).unwrap();
        let mut c = String::new();
        writeln!(c, "Package: {}", self.name).unwrap();
        if let Some(s) = &self.source {
            writeln!(c, "Source: {s}").unwrap();
        }
        writeln!(c, "Version: {}", self.version).unwrap();
        writeln!(c, "Architecture: {}", self.arch).unwrap();
        writeln!(c, "Maintainer: Test <test@invalid>").unwrap();
        if let Some(s) = &self.section {
            writeln!(c, "Section: {s}").unwrap();
        }
        if let Some(p) = &self.priority {
            writeln!(c, "Priority: {p}").unwrap();
        }
        for (k, v) in &self.fields {
            writeln!(c, "{k}: {v}").unwrap();
        }
        writeln!(c, "Description: {}", self.description).unwrap();
        fs::write(
            r.join("DEBIAN/control"),
            self.raw_control.as_deref().unwrap_or(&c),
        )
        .unwrap();
        for (p, body) in &self.files {
            let f = r.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, body).unwrap();
        }
        fs::create_dir_all(out_dir).unwrap();
        let out = out_dir.join(self.file_name());
        // --nocheck: tests also build packages dpkg-deb would refuse.
        run(Command::new("dpkg-deb")
            .arg("--nocheck")
            .env("SOURCE_DATE_EPOCH", EPOCH)
            .arg("--root-owner-group")
            .arg(format!("-Z{}", self.compression))
            .arg("--build")
            .arg(r)
            .arg(&out)
            .stdout(std::process::Stdio::null()));
        out
    }
}

/// A source package to build with dpkg-source.
#[derive(Clone, Debug)]
pub struct Src {
    pub name: String,
    /// Full version, with epoch and revision if any. No revision means a
    /// native package.
    pub version: String,
    /// Binary packages the control file declares: name and architecture.
    pub binaries: Vec<(String, String)>,
    pub section: String,
    /// `None` leaves Priority out of debian/control's source paragraph.
    pub priority: Option<String>,
    /// Content of the one upstream file; the same content gives the same
    /// orig tarball bytes.
    pub upstream: String,
}

impl Src {
    pub fn new(name: &str, version: &str) -> Src {
        Src {
            name: name.into(),
            version: version.into(),
            binaries: vec![(name.into(), "any".into())],
            section: "utils".into(),
            priority: Some("optional".into()),
            upstream: format!("{name} upstream source\n"),
        }
    }

    fn no_epoch(&self) -> &str {
        self.version
            .split_once(':')
            .map_or(self.version.as_str(), |(_, v)| v)
    }

    fn upstream_version(&self) -> &str {
        let v = self.no_epoch();
        v.rsplit_once('-').map_or(v, |(u, _)| u)
    }

    pub fn is_native(&self) -> bool {
        !self.no_epoch().contains('-')
    }

    /// Build into `out_dir` (the .dsc and its tarballs) and return the .dsc.
    pub fn build(&self, out_dir: &Path) -> PathBuf {
        fs::create_dir_all(out_dir).unwrap();
        let work = tempfile::tempdir().unwrap();
        let w = work.path();
        let up = self.upstream_version();
        let tree_name = format!("{}-{}", self.name, up);
        let tree = w.join(&tree_name);
        fs::create_dir_all(tree.join("debian/source")).unwrap();
        fs::write(tree.join("README"), &self.upstream).unwrap();
        if !self.is_native() {
            // A deterministic orig tarball: sorted, fixed owners and times,
            // gzip without a name or time stamp.
            let orig = w.join(format!("{}_{}.orig.tar.gz", self.name, up));
            run(Command::new("bash").current_dir(w).arg("-c").arg(format!(
                "tar --sort=name --mtime=@{EPOCH} --owner=0 --group=0 --numeric-owner \
                 -cf - {tree_name} | gzip -n9 > {}",
                orig.display()
            )));
        }
        let format = if self.is_native() {
            "3.0 (native)"
        } else {
            "3.0 (quilt)"
        };
        fs::write(tree.join("debian/source/format"), format!("{format}\n")).unwrap();
        let mut control = format!("Source: {}\nSection: {}\n", self.name, self.section);
        if let Some(p) = &self.priority {
            writeln!(control, "Priority: {p}").unwrap();
        }
        control.push_str("Maintainer: Test <test@invalid>\nStandards-Version: 4.7.0\n");
        for (b, arch) in &self.binaries {
            write!(
                control,
                "\nPackage: {b}\nArchitecture: {arch}\nDescription: {b} fixture\n test\n"
            )
            .unwrap();
        }
        fs::write(tree.join("debian/control"), control).unwrap();
        fs::write(
            tree.join("debian/changelog"),
            format!(
                "{} ({}) unstable; urgency=medium\n\n  * Fixture.\n\n \
                 -- Test <test@invalid>  Tue, 14 Nov 2023 22:13:20 +0000\n",
                self.name, self.version
            ),
        )
        .unwrap();
        fs::write(
            tree.join("debian/rules"),
            "#!/usr/bin/make -f\n%:\n\tdh $@\n",
        )
        .unwrap();
        run(Command::new("dpkg-source")
            .current_dir(w)
            .env("SOURCE_DATE_EPOCH", EPOCH)
            .args(["--no-check", "-b", &tree_name])
            .stdout(std::process::Stdio::null()));
        let dsc_name = format!("{}_{}.dsc", self.name, self.no_epoch());
        for e in fs::read_dir(w).unwrap() {
            let p = e.unwrap().path();
            if p.is_file() {
                fs::copy(&p, out_dir.join(p.file_name().unwrap())).unwrap();
            }
        }
        out_dir.join(dsc_name)
    }
}

// --------------------------------------------------------------------- conf

/// One `conf/distributions` stanza, with the mirror's defaults.
#[derive(Clone, Debug)]
pub struct Dist {
    pub codename: String,
    pub architectures: String,
    pub description: String,
    pub pull: Option<String>,
    /// `None` leaves the field out (reprepro's default).
    pub tracking: Option<String>,
    pub dsc_indices: Option<String>,
    pub components: String,
}

impl Dist {
    pub fn new(codename: &str) -> Dist {
        Dist {
            codename: codename.into(),
            architectures: "source amd64 arm64".into(),
            description: "Apt repository for several unofficial packages".into(),
            pull: None,
            tracking: Some("minimal".into()),
            dsc_indices: Some("Sources Release .gz".into()),
            components: "main".into(),
        }
    }

    /// No Tracking and no DscIndices: a plain reprepro setup.
    pub fn plain(mut self) -> Dist {
        self.tracking = None;
        self.dsc_indices = None;
        self
    }

    pub fn pull(mut self, rule: &str) -> Dist {
        self.pull = Some(rule.into());
        self
    }

    /// The stanza in the same field order the mirror's conf uses.
    pub fn stanza(&self, sign_with: &str) -> String {
        let mut s = format!(
            "Codename: {c}\nArchitectures: {a}\nComponents: {m}\nDescription: {d}\n\
             SignWith: {sign_with}\nSuite: {c}\n",
            c = self.codename,
            a = self.architectures,
            m = self.components,
            d = self.description
        );
        if let Some(t) = &self.tracking {
            writeln!(s, "Tracking: {t}").unwrap();
        }
        if let Some(i) = &self.dsc_indices {
            writeln!(s, "DscIndices: {i}").unwrap();
        }
        if let Some(p) = &self.pull {
            writeln!(s, "Pull: {p}").unwrap();
        }
        s
    }
}

/// A `conf/pulls` rule.
#[derive(Clone, Debug)]
pub struct PullRule {
    pub name: String,
    pub from: String,
}

// ----------------------------------------------------------------- the tools

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Reprepro,
    Aptsmith,
}

impl Tool {
    pub fn binary(self) -> PathBuf {
        match self {
            Tool::Reprepro => PathBuf::from("reprepro"),
            Tool::Aptsmith => PathBuf::from(env!("CARGO_BIN_EXE_aptsmith")),
        }
    }
}

/// What one command printed and returned.
#[derive(Debug)]
pub struct CmdOutput {
    pub args: Vec<String>,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// One repository laid out like the mirror's.
pub struct Repo {
    pub root: PathBuf,
    pub tool: Tool,
    pub gnupg_home: PathBuf,
    /// Folder holding conf/ and db/ (`reprepro`, or `reprepro-free`).
    pub state_dir: String,
    /// Folder for dists/ and pool/ (`apt`, or `apt-free`).
    pub out_dir: String,
}

impl Repo {
    pub fn confdir(&self) -> PathBuf {
        self.root.join(&self.state_dir).join("conf")
    }
    pub fn dbdir(&self) -> PathBuf {
        self.root.join(&self.state_dir).join("db")
    }
    /// The working directory, where `dists/` and `pool/` are written.
    pub fn outdir(&self) -> PathBuf {
        self.root.join(&self.out_dir)
    }

    /// Create the layout and write `conf/`.
    pub fn create(
        root: &Path,
        tool: Tool,
        key: &TestKey,
        dists: &[Dist],
        pulls: &[PullRule],
    ) -> Repo {
        Repo::create_lane(root, "reprepro", "apt", tool, key, dists, pulls)
    }

    /// Like `create`, with the conf/db folder and the output folder named
    /// (the mirror's free lane is `reprepro-free` and `apt-free`).
    pub fn create_lane(
        root: &Path,
        state_dir: &str,
        out_dir: &str,
        tool: Tool,
        key: &TestKey,
        dists: &[Dist],
        pulls: &[PullRule],
    ) -> Repo {
        let repo = Repo {
            root: root.to_path_buf(),
            tool,
            gnupg_home: key.gnupg_home.clone(),
            state_dir: state_dir.into(),
            out_dir: out_dir.into(),
        };
        fs::create_dir_all(repo.confdir()).unwrap();
        fs::create_dir_all(repo.dbdir()).unwrap();
        fs::create_dir_all(repo.outdir()).unwrap();
        let body: Vec<String> = dists.iter().map(|d| d.stanza(&key.fingerprint)).collect();
        fs::write(repo.confdir().join("distributions"), body.join("\n")).unwrap();
        if !pulls.is_empty() {
            let body: Vec<String> = pulls
                .iter()
                .map(|p| format!("Name: {}\nFrom: {}\n", p.name, p.from))
                .collect();
            fs::write(repo.confdir().join("pulls"), body.join("\n")).unwrap();
        }
        repo
    }

    /// Run the tool the way `generate_index.sh` does:
    /// `<tool> --dbdir <db> --confdir <conf> <args…>` from the output dir.
    pub fn cmd(&self, args: &[&str]) -> CmdOutput {
        let out = Command::new(self.tool.binary())
            .current_dir(self.outdir())
            .env("GNUPGHOME", &self.gnupg_home)
            .env("LC_ALL", "C.UTF-8")
            .arg("--dbdir")
            .arg(self.dbdir())
            .arg("--confdir")
            .arg(self.confdir())
            .args(args)
            .output()
            .unwrap_or_else(|e| panic!("cannot run {:?}: {e}", self.tool));
        CmdOutput {
            args: args.iter().map(|s| s.to_string()).collect(),
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    /// Run a list of commands; panic on the first unexpected failure.
    pub fn script(&self, cmds: &[Vec<String>]) -> Vec<CmdOutput> {
        cmds.iter()
            .map(|c| {
                let args: Vec<&str> = c.iter().map(String::as_str).collect();
                self.cmd(&args)
            })
            .collect()
    }
}

/// Shorthand to build a command list: `cmds![["export", "trixie"], …]`.
#[macro_export]
macro_rules! cmds {
    ($([$($a:expr),* $(,)?]),* $(,)?) => {
        [$(vec![$(String::from($a)),*]),*]
    };
}

/// The usual pair: the same conf for each tool under one temporary root.
pub struct Pair {
    pub tmp: tempfile::TempDir,
    pub key: TestKey,
    pub fixtures: PathBuf,
}

impl Pair {
    pub fn new() -> Pair {
        let tmp = tempfile::tempdir().unwrap();
        let key = TestKey::new(tmp.path());
        let fixtures = tmp.path().join("fixtures");
        fs::create_dir_all(&fixtures).unwrap();
        Pair { tmp, key, fixtures }
    }

    /// A repository for one tool, under `<tmp>/<label>`.
    pub fn repo(&self, label: &str, tool: Tool, dists: &[Dist], pulls: &[PullRule]) -> Repo {
        Repo::create(&self.tmp.path().join(label), tool, &self.key, dists, pulls)
    }

    pub fn path(&self, p: &str) -> String {
        self.fixtures.join(p).to_string_lossy().into_owned()
    }
}

// ------------------------------------------------------------ oracle runs

/// What must match between the tools for one command. Only published
/// files matter, so messages are free to differ, except what the mirror's
/// script reads: the output of `list`/`listfilter` (data it uses) and the
/// `ERROR: '<file>' cannot be included` lines it records as failures.
pub fn normalized(o: &CmdOutput, root: &Path) -> Vec<String> {
    let r = root.to_string_lossy();
    let listing = o.args.iter().any(|a| a == "list" || a == "listfilter");
    let mut out: Vec<String> = Vec::new();
    if listing {
        out.extend(o.stdout.lines().map(String::from));
    }
    out.extend(
        format!("{}{}", o.stdout, o.stderr)
            .lines()
            .filter(|l| l.starts_with("ERROR: '") && l.contains("' cannot be included"))
            .map(String::from),
    );
    out.into_iter()
        .map(|l| l.replace(r.as_ref(), "<root>"))
        .collect()
}

/// Run the same commands with reprepro and aptsmith, each in its own
/// repository with the same conf, and check that every command gives the
/// same exit status and the lines the mirror reads (see `normalized`),
/// and that the final trees match.
pub fn same_as_reprepro(
    pair: &Pair,
    label: &str,
    dists: &[Dist],
    pulls: &[PullRule],
    cmds: &[Vec<String>],
) {
    let a = pair.repo(&format!("{label}-reprepro"), Tool::Reprepro, dists, pulls);
    let b = pair.repo(&format!("{label}-aptsmith"), Tool::Aptsmith, dists, pulls);
    for c in cmds {
        let args: Vec<&str> = c.iter().map(String::as_str).collect();
        let (oa, ob) = (a.cmd(&args), b.cmd(&args));
        let (na, nb) = (normalized(&oa, &a.root), normalized(&ob, &b.root));
        assert_eq!(
            (oa.code, &na),
            (ob.code, &nb),
            "{label}: {c:?}\nreprepro: {oa:?}\naptsmith: {ob:?}"
        );
    }
    let report = aptsmith::compare::compare_trees(
        &a.outdir(),
        &b.outdir(),
        &aptsmith::compare::Options {
            keyring: pair.key.keyring.clone(),
        },
    );
    assert!(report.is_empty(), "{label}: {report}");
}
