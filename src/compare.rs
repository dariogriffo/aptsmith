//! Compares two repository trees (`dists/` and `pool/`) and reports every
//! difference that matters to apt.
//!
//! Rules:
//! - `pool/`: same files, same bytes.
//! - `Packages`, `Sources`, per-component `Release`: same bytes.
//! - `*.gz`: same bytes, or else the same text once decompressed. apt checks
//!   the hashes the signed Release lists, not reprepro's compressor, so the
//!   compressed bytes are free to differ.
//! - top-level `dists/<suite>/Release`: same bytes once the `Date:` line and
//!   the size and hashes of `.gz` entries are set aside; and in each tree, every file it lists that exists must have
//!   the size and hashes it lists.
//! - `Release.gpg` and `InRelease`: never compared as bytes (a signature
//!   holds its own time). In each tree, both must verify with gpgv and sqv
//!   against the given keyring, and `InRelease` must sign exactly the text of
//!   `Release`.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};

/// Which tree a finding is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Side::Left => "left",
            Side::Right => "right",
        })
    }
}

/// What kind of difference was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The file is in one tree only.
    OnlyIn(Side),
    /// A file or a symlink against something else.
    TypeDiffers,
    /// Symlinks pointing to different targets.
    LinkTarget { left: String, right: String },
    /// Binary files with different bytes.
    Bytes,
    /// Text files with different bytes: a unified diff.
    Text(String),
    /// Compressed files whose decompressed text differs: a unified diff.
    Decompressed(String),
    /// A compressed file that cannot be read.
    BadCompression(Side, String),
    /// A signature that does not verify, or signs the wrong text.
    Signature(Side, String),
    /// A Release file whose listed size or hash does not match the file.
    ReleaseList(Side, String),
}

/// One difference: a path relative to the tree root and its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub path: String,
    pub kind: Kind,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            Kind::OnlyIn(s) => write!(f, "{}: only in {s}", self.path),
            Kind::TypeDiffers => write!(f, "{}: file type differs", self.path),
            Kind::LinkTarget { left, right } => {
                write!(
                    f,
                    "{}: symlink target {left} (left) vs {right} (right)",
                    self.path
                )
            }
            Kind::Bytes => write!(f, "{}: bytes differ", self.path),
            Kind::Text(d) => write!(f, "{}: text differs\n{d}", self.path),
            Kind::Decompressed(d) => write!(f, "{}: decompressed text differs\n{d}", self.path),
            Kind::BadCompression(s, m) => write!(f, "{}: cannot decompress ({s}): {m}", self.path),
            Kind::Signature(s, m) => write!(f, "{}: signature ({s}): {m}", self.path),
            Kind::ReleaseList(s, m) => write!(f, "{}: Release list ({s}): {m}", self.path),
        }
    }
}

/// A full comparison result.
#[derive(Debug, Default)]
pub struct Report {
    pub differences: Vec<Difference>,
}

impl Report {
    pub fn is_empty(&self) -> bool {
        self.differences.is_empty()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.differences.is_empty() {
            return writeln!(f, "trees match");
        }
        writeln!(f, "{} difference(s):", self.differences.len())?;
        for d in &self.differences {
            writeln!(f, "- {d}")?;
        }
        Ok(())
    }
}

/// Settings for a comparison.
#[derive(Clone, Debug)]
pub struct Options {
    /// Public keyring, binary (gpgv refuses armoured ones), the signatures
    /// must verify with.
    pub keyring: PathBuf,
}

/// Compare the `dists/` and `pool/` trees under two output directories.
pub fn compare_trees(left: &Path, right: &Path, opts: &Options) -> Report {
    compare_parts(left, right, opts, &["dists", "pool"])
}

/// Compare only the named top folders (`dists`, `pool`) of two trees.
pub fn compare_parts(left: &Path, right: &Path, opts: &Options, tops: &[&str]) -> Report {
    let mut report = Report::default();
    let lp = list(left, tops);
    let rp = list(right, tops);
    for p in lp.union(&rp) {
        let (l, r) = (left.join(p), right.join(p));
        let rel = p.to_string_lossy().into_owned();
        match (lp.contains(p), rp.contains(p)) {
            (true, false) => report.push(&rel, Kind::OnlyIn(Side::Left)),
            (false, true) => report.push(&rel, Kind::OnlyIn(Side::Right)),
            _ => compare_one(&rel, &l, &r, &mut report),
        }
    }
    for (side, root, paths) in [(Side::Left, left, &lp), (Side::Right, right, &rp)] {
        for p in paths.iter().filter(|p| is_top_release(p)) {
            check_release(side, root, p, opts, &mut report);
        }
    }
    report
}

impl Report {
    fn push(&mut self, path: &str, kind: Kind) {
        self.differences.push(Difference {
            path: path.to_string(),
            kind,
        });
    }
}

/// Every file and symlink under the `tops` folders, relative to `root`.
fn list(root: &Path, tops: &[&str]) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    for top in tops {
        let base = root.join(top);
        if !base.exists() {
            continue;
        }
        for e in walkdir::WalkDir::new(&base).follow_links(false) {
            let e = e.expect("cannot walk tree");
            if !e.file_type().is_dir() {
                out.insert(e.path().strip_prefix(root).unwrap().to_path_buf());
            }
        }
    }
    out
}

/// `dists/<suite>/Release`, the file the suite's signatures cover.
fn is_top_release(p: &Path) -> bool {
    let parts: Vec<_> = p.components().collect();
    parts.len() == 3 && parts[0].as_os_str() == "dists" && parts[2].as_os_str() == "Release"
}

fn file_name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

fn compare_one(rel: &str, l: &Path, r: &Path, report: &mut Report) {
    let (lm, rm) = (
        fs::symlink_metadata(l).unwrap(),
        fs::symlink_metadata(r).unwrap(),
    );
    if lm.file_type().is_symlink() || rm.file_type().is_symlink() {
        if lm.file_type().is_symlink() != rm.file_type().is_symlink() {
            report.push(rel, Kind::TypeDiffers);
            return;
        }
        let (lt, rt) = (fs::read_link(l).unwrap(), fs::read_link(r).unwrap());
        if lt != rt {
            report.push(
                rel,
                Kind::LinkTarget {
                    left: lt.to_string_lossy().into_owned(),
                    right: rt.to_string_lossy().into_owned(),
                },
            );
        }
        return;
    }
    let name = file_name(Path::new(rel));
    if name == "Release.gpg" || name == "InRelease" {
        return; // checked per tree in check_release
    }
    let (lb, rb) = (fs::read(l).unwrap(), fs::read(r).unwrap());
    if is_top_release(Path::new(rel)) {
        let (lt, rt) = (strip_date(&lb), strip_date(&rb));
        if lt != rt {
            report.push(rel, Kind::Text(unified(&lt, &rt)));
        }
        return;
    }
    if lb == rb {
        return;
    }
    if name.ends_with(".gz") {
        match (gunzip(&lb), gunzip(&rb)) {
            (Ok(a), Ok(b)) if a == b => {}
            (Ok(a), Ok(b)) => report.push(
                rel,
                Kind::Decompressed(unified(
                    &String::from_utf8_lossy(&a),
                    &String::from_utf8_lossy(&b),
                )),
            ),
            (Err(e), _) => report.push(rel, Kind::BadCompression(Side::Left, e)),
            (_, Err(e)) => report.push(rel, Kind::BadCompression(Side::Right, e)),
        }
        return;
    }
    if rel.starts_with("dists/")
        && let (Ok(a), Ok(b)) = (std::str::from_utf8(&lb), std::str::from_utf8(&rb))
    {
        report.push(rel, Kind::Text(unified(a, b)));
        return;
    }
    report.push(rel, Kind::Bytes);
}

/// The Release text without its `Date:` line, and with the size and hash
/// of every `.gz` entry masked: compressed bytes may differ (their listed
/// values are checked against the files in each tree instead).
fn strip_date(b: &[u8]) -> String {
    String::from_utf8_lossy(b)
        .split_inclusive('\n')
        .filter(|l| !l.starts_with("Date:"))
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if l.starts_with(' ') && f.len() == 3 && f[2].ends_with(".gz") {
                format!(" <gz> <gz> {}\n", f[2])
            } else {
                l.to_string()
            }
        })
        .collect()
}

fn unified(a: &str, b: &str) -> String {
    similar::TextDiff::from_lines(a, b)
        .unified_diff()
        .context_radius(2)
        .header("left", "right")
        .to_string()
}

fn gunzip(b: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(b)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Check one suite in one tree: signatures and the Release file list.
fn check_release(side: Side, root: &Path, release: &Path, opts: &Options, report: &mut Report) {
    let dir = root.join(release.parent().unwrap());
    let rel_dir = release.parent().unwrap().to_string_lossy().into_owned();
    let release_path = root.join(release);
    let release_bytes = fs::read(&release_path).unwrap();

    // Release.gpg: detached signature over Release.
    let gpg = dir.join("Release.gpg");
    let gpg_rel = format!("{rel_dir}/Release.gpg");
    if gpg.exists() {
        if let Err(e) = gpgv(
            &opts.keyring,
            &[gpg.as_path(), release_path.as_path()],
            None,
        ) {
            report.push(&gpg_rel, Kind::Signature(side, format!("gpgv: {e}")));
        }
        let mut c = Command::new("sqv");
        c.arg("--keyring")
            .arg(&opts.keyring)
            .arg("--signature-file")
            .arg(&gpg)
            .arg(&release_path);
        if let Err(e) = check_cmd(&mut c) {
            report.push(&gpg_rel, Kind::Signature(side, format!("sqv: {e}")));
        }
    } else {
        report.push(&gpg_rel, Kind::Signature(side, "missing".into()));
    }

    // InRelease: clear-signed Release.
    let inr = dir.join("InRelease");
    let inr_rel = format!("{rel_dir}/InRelease");
    if inr.exists() {
        let tmp = tempdir_for_output();
        let out = tmp.join("gpgv.out");
        match gpgv(&opts.keyring, &[inr.as_path()], Some(&out)) {
            Err(e) => report.push(&inr_rel, Kind::Signature(side, format!("gpgv: {e}"))),
            Ok(()) => {
                if fs::read(&out).unwrap() != release_bytes {
                    report.push(
                        &inr_rel,
                        Kind::Signature(side, "gpgv: signed text is not Release".into()),
                    );
                }
            }
        }
        let out = tmp.join("sqv.out");
        let mut c = Command::new("sqv");
        c.arg("--keyring")
            .arg(&opts.keyring)
            .arg("--output")
            .arg(&out)
            .arg("--cleartext")
            .arg(&inr);
        match check_cmd(&mut c) {
            Err(e) => report.push(&inr_rel, Kind::Signature(side, format!("sqv: {e}"))),
            Ok(()) => {
                // The Cleartext Signature Framework does not sign the line
                // break before the signature, and sqv leaves it out.
                let mut signed = fs::read(&out).unwrap();
                signed.push(b'\n');
                if signed != release_bytes {
                    report.push(
                        &inr_rel,
                        Kind::Signature(side, "sqv: signed text is not Release".into()),
                    );
                }
            }
        }
        let _ = fs::remove_dir_all(&tmp);
    } else {
        report.push(&inr_rel, Kind::Signature(side, "missing".into()));
    }

    // Every file the Release lists, when present, must match.
    let text = String::from_utf8_lossy(&release_bytes);
    for (algo, hash, size, name) in release_entries(&text) {
        let f = dir.join(&name);
        let Ok(bytes) = fs::read(&f) else { continue };
        let entry = format!("{rel_dir}/{name}");
        if bytes.len() as u64 != size {
            report.push(
                &entry,
                Kind::ReleaseList(side, format!("size {} listed, {} found", size, bytes.len())),
            );
            continue;
        }
        let got = match algo.as_str() {
            "MD5Sum" => hex::encode(Md5::digest(&bytes)),
            "SHA1" => hex::encode(Sha1::digest(&bytes)),
            "SHA256" => hex::encode(Sha256::digest(&bytes)),
            _ => continue,
        };
        if got != hash {
            report.push(
                &entry,
                Kind::ReleaseList(side, format!("{algo} {hash} listed, {got} found")),
            );
        }
    }
}

/// `(algorithm, hash, size, path)` for every line of every checksum block.
pub fn release_entries(text: &str) -> Vec<(String, String, u64, String)> {
    let mut out = Vec::new();
    let mut algo: Option<String> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(' ') {
            let f: Vec<&str> = rest.split_whitespace().collect();
            if let Some(a) = &algo
                && f.len() == 3
                && let Ok(size) = f[1].parse()
            {
                out.push((a.clone(), f[0].to_string(), size, f[2].to_string()));
            }
        } else {
            algo = line.strip_suffix(':').map(str::to_string);
        }
    }
    out
}

fn tempdir_for_output() -> PathBuf {
    let mut p = std::env::temp_dir();
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    p.push(format!("aptsmith-compare-{}-{n}", std::process::id()));
    fs::create_dir_all(&p).unwrap();
    p
}

fn gpgv(keyring: &Path, files: &[&Path], output: Option<&Path>) -> Result<(), String> {
    let mut c = Command::new("gpgv");
    c.arg("--keyring").arg(keyring);
    if let Some(o) = output {
        c.arg("--output").arg(o);
    }
    c.args(files);
    check_cmd(&mut c)
}

fn check_cmd(c: &mut Command) -> Result<(), String> {
    let out = c.output().map_err(|e| format!("cannot run: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}
