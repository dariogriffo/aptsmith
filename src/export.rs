//! Writing a suite's indices and Release files (reprepro's `export`).
//!
//! For every component: one `binary-<arch>` folder per binary architecture,
//! in conf order, then `source` if the suite has it. Each holds its index,
//! the gzip of it, and a small Release. The top Release lists them all with
//! MD5Sum, SHA1 and SHA256, `Sources` included although only `Sources.gz`
//! is written (`DscIndices: Sources Release .gz`).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::conf::{Distribution, Layout};
use crate::db::{State, target_id};
use crate::deb::Checksums;
use crate::{packages, sign};

/// One file a Release lists, written or not.
struct Listed {
    path: String,
    sums: Checksums,
    /// `None`: listed only (reprepro's uncompressed Sources).
    bytes: Option<Vec<u8>>,
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::best());
    e.write_all(data).expect("writing to memory");
    e.finish().expect("writing to memory")
}

/// The small per-folder Release (reprepro's field order).
fn component_release(d: &Distribution, component: &str, arch: &str) -> String {
    let mut s = String::new();
    if let Some(suite) = &d.suite {
        s.push_str(&format!("Archive: {suite}\n"));
    }
    s.push_str(&format!("Component: {component}\nArchitecture: {arch}\n"));
    if let Some(desc) = &d.description {
        s.push_str(&format!("Description: {desc}\n"));
    }
    s
}

/// `Date:` as reprepro writes it: `Tue, 29 Dec 2026 11:01:44 UTC`.
pub fn release_date(unix: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = unix.div_euclid(86400);
    let secs = unix.rem_euclid(86400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} UTC",
        DAYS[days.rem_euclid(7) as usize],
        day,
        MONTHS[(month - 1) as usize],
        year,
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// The top-level Release text.
fn top_release(d: &Distribution, date: &str, listed: &[Listed]) -> String {
    let mut s = String::new();
    if let Some(suite) = &d.suite {
        s.push_str(&format!("Suite: {suite}\n"));
    }
    s.push_str(&format!(
        "Codename: {}\nDate: {date}\nArchitectures:",
        d.codename
    ));
    for a in d.binary_architectures() {
        s.push(' ');
        s.push_str(a);
    }
    s.push_str("\nComponents:");
    for c in &d.components {
        s.push(' ');
        s.push_str(c);
    }
    if let Some(desc) = &d.description {
        s.push_str(&format!("\nDescription: {desc}"));
    }
    s.push('\n');
    for (header, pick) in [
        (
            "MD5Sum:",
            (|c: &Checksums| c.md5.clone()) as fn(&Checksums) -> String,
        ),
        ("SHA1:", |c| c.sha1.clone()),
        ("SHA256:", |c| c.sha256.clone()),
    ] {
        s.push_str(header);
        s.push('\n');
        for f in listed {
            s.push_str(&format!(" {} {} {}\n", pick(&f.sums), f.sums.size, f.path));
        }
    }
    s
}

/// Write a file through a temporary name, so readers never see half of it.
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    }
    let tmp = PathBuf::from(format!("{}.new", path.display()));
    fs::write(&tmp, bytes).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

/// Export one suite from `state`, dated `unix` (seconds since the epoch).
pub fn export(
    layout: &Layout,
    d: &Distribution,
    state: &State,
    signer: &sign::Signer,
    unix: i64,
) -> Result<(), String> {
    let mut listed: Vec<Listed> = Vec::new();
    let empty = Default::default();
    for comp in &d.components {
        let mut parts: Vec<(&str, &str)> =
            d.binary_architectures().map(|a| (a, "binary")).collect();
        if d.has_source() {
            parts.push(("source", "source"));
        }
        for (arch, kind) in parts {
            let target = state
                .targets
                .get(&target_id(&d.codename, comp, arch))
                .unwrap_or(&empty);
            let index = packages::file(target.iter().map(|(n, p)| (n.as_str(), p.entry.as_str())));
            let dir = if kind == "source" {
                format!("{comp}/source")
            } else {
                format!("{comp}/binary-{arch}")
            };
            let (name, write_plain) = if kind == "source" {
                ("Sources", false)
            } else {
                ("Packages", true)
            };
            let gz = gzip(index.as_bytes());
            listed.push(Listed {
                path: format!("{dir}/{name}"),
                sums: Checksums::of_bytes(index.as_bytes()),
                bytes: write_plain.then(|| index.into_bytes()),
            });
            listed.push(Listed {
                path: format!("{dir}/{name}.gz"),
                sums: Checksums::of_bytes(&gz),
                bytes: Some(gz),
            });
            let rel = component_release(d, comp, arch).into_bytes();
            listed.push(Listed {
                path: format!("{dir}/Release"),
                sums: Checksums::of_bytes(&rel),
                bytes: Some(rel),
            });
        }
    }
    let base = layout.distdir().join(&d.codename);
    for f in &listed {
        if let Some(b) = &f.bytes {
            write_file(&base.join(&f.path), b)?;
        }
    }
    let release = top_release(d, &release_date(unix), &listed);
    match &d.sign_with {
        Some(key) => {
            let (inrelease, detached) = sign::sign_release(signer, release.as_bytes(), key)?;
            write_file(&base.join("Release"), release.as_bytes())?;
            write_file(&base.join("InRelease"), &inrelease)?;
            write_file(&base.join("Release.gpg"), &detached)?;
        }
        None => write_file(&base.join("Release"), release.as_bytes())?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(release_date(0), "Thu, 01 Jan 1970 00:00:00 UTC");
        assert_eq!(release_date(1_798_543_304), "Tue, 29 Dec 2026 11:21:44 UTC");
        assert_eq!(release_date(951_782_400), "Tue, 29 Feb 2000 00:00:00 UTC");
    }
}
