//! `import`: build aptsmith's state from a tree reprepro published.
//!
//! For every suite in conf, every component and every part (binary
//! architectures, then source), the index is read (`Packages`, or
//! `Sources.gz` for source) and each entry is kept exactly as written.
//! Every pool file an entry names must exist with the size and checksums
//! the entry gives; anything else is a problem and nothing is saved.
//!
//! Pool files no index names are recorded too, with the checksums read
//! from disk: reprepro keeps such files in its own database (it leaves them
//! after a command with errors), so including the same file again must
//! succeed and a different one must be refused, as with reprepro.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use crate::conf::{Config, Distribution, Layout};
use crate::db::{Package, State, target_id};
use crate::deb::Checksums;

/// Paragraphs of an index, each with its trailing newline, as written.
fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.split_inclusive('\n') {
        if line == "\n" {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push_str(line);
        }
    }
    if !cur.is_empty() {
        if !cur.ends_with('\n') {
            cur.push('\n');
        }
        out.push(cur);
    }
    out
}

/// A field's first line, trimmed.
fn field<'a>(p: &'a crate::control::Paragraph, name: &str) -> Option<&'a str> {
    p.get(name).map(|v| v.lines().next().unwrap_or("").trim())
}

/// `<hash> <size> <name>` lines of a multi-line field.
fn file_list(p: &crate::control::Paragraph, name: &str) -> Vec<(String, u64, String)> {
    p.get(name)
        .map(|v| {
            v.lines()
                .filter_map(|l| {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    (f.len() == 3).then(|| {
                        (
                            f[0].to_string(),
                            f[1].parse().unwrap_or(u64::MAX),
                            f[2].to_string(),
                        )
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn read_index(path: &Path) -> Result<Option<String>, String> {
    let gz = path.extension().is_some_and(|e| e == "gz");
    let raw = match fs::read(path) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let bytes = if gz {
        let mut out = Vec::new();
        flate2::read::MultiGzDecoder::new(&raw[..])
            .read_to_end(&mut out)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        out
    } else {
        raw
    };
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| format!("{}: not UTF-8", path.display()))
}

/// What an import found.
#[derive(Debug, Default)]
pub struct Report {
    pub state: State,
    pub problems: Vec<String>,
    /// Pool files no index names.
    pub unreferenced: Vec<String>,
    pub packages: usize,
}

/// Record that `key` must have `sums`; disagreeing indices are a problem.
fn expect(
    want: &mut BTreeMap<String, Checksums>,
    problems: &mut Vec<String>,
    key: &str,
    sums: Checksums,
    why: &str,
) {
    match want.get(key) {
        Some(old) if *old != sums => problems.push(format!(
            "{key}: {why} gives other checksums than another index"
        )),
        Some(_) => {}
        None => {
            want.insert(key.to_string(), sums);
        }
    }
}

fn import_binary(
    d: &Distribution,
    comp: &str,
    arch: &str,
    text: &str,
    r: &mut Report,
    want: &mut BTreeMap<String, Checksums>,
) {
    let target = target_id(&d.codename, comp, arch);
    let where_ = format!("dists/{}/{comp}/binary-{arch}/Packages", d.codename);
    for raw in paragraphs(text) {
        let p = match crate::control::Paragraph::parse_one(&raw) {
            Ok(p) => p,
            Err(e) => {
                r.problems.push(format!("{where_}: {e}"));
                continue;
            }
        };
        let (Some(name), Some(version), Some(filename)) = (
            field(&p, "Package"),
            field(&p, "Version"),
            field(&p, "Filename"),
        ) else {
            r.problems.push(format!(
                "{where_}: entry without Package, Version or Filename"
            ));
            continue;
        };
        let sums = Checksums {
            size: field(&p, "Size")
                .and_then(|s| s.parse().ok())
                .unwrap_or(u64::MAX),
            md5: field(&p, "MD5sum").unwrap_or("").to_string(),
            sha1: field(&p, "SHA1").unwrap_or("").to_string(),
            sha256: field(&p, "SHA256").unwrap_or("").to_string(),
        };
        expect(want, &mut r.problems, filename, sums, &where_);
        let src = field(&p, "Source").unwrap_or(name);
        let source = src.split_whitespace().next().unwrap_or(name).to_string();
        let source_version = src
            .split_once('(')
            .and_then(|(_, v)| v.split_once(')'))
            .map_or(version, |(v, _)| v.trim())
            .to_string();
        let pkg = Package {
            version: version.to_string(),
            source,
            source_version,
            entry: raw.clone(),
            files: vec![filename.to_string()],
        };
        if r.state
            .targets
            .entry(target.clone())
            .or_default()
            .insert(name.to_string(), pkg)
            .is_some()
        {
            r.problems.push(format!("{where_}: {name} is listed twice"));
        }
        r.packages += 1;
    }
}

fn import_source(
    d: &Distribution,
    comp: &str,
    text: &str,
    r: &mut Report,
    want: &mut BTreeMap<String, Checksums>,
) {
    let target = target_id(&d.codename, comp, "source");
    let where_ = format!("dists/{}/{comp}/source/Sources.gz", d.codename);
    for raw in paragraphs(text) {
        let p = match crate::control::Paragraph::parse_one(&raw) {
            Ok(p) => p,
            Err(e) => {
                r.problems.push(format!("{where_}: {e}"));
                continue;
            }
        };
        let (Some(name), Some(version), Some(dir)) = (
            field(&p, "Package"),
            field(&p, "Version"),
            field(&p, "Directory"),
        ) else {
            r.problems.push(format!(
                "{where_}: entry without Package, Version or Directory"
            ));
            continue;
        };
        let md5 = file_list(&p, "Files");
        let sha1: BTreeMap<String, String> = file_list(&p, "Checksums-Sha1")
            .into_iter()
            .map(|(h, _, n)| (n, h))
            .collect();
        let sha256: BTreeMap<String, String> = file_list(&p, "Checksums-Sha256")
            .into_iter()
            .map(|(h, _, n)| (n, h))
            .collect();
        if md5.is_empty() {
            r.problems.push(format!("{where_}: {name} lists no files"));
            continue;
        }
        let mut files = Vec::new();
        for (h, size, f) in md5 {
            let key = format!("{dir}/{f}");
            let sums = Checksums {
                size,
                md5: h,
                sha1: sha1.get(&f).cloned().unwrap_or_default(),
                sha256: sha256.get(&f).cloned().unwrap_or_default(),
            };
            expect(want, &mut r.problems, &key, sums, &where_);
            files.push(key);
        }
        let pkg = Package {
            version: version.to_string(),
            source: name.to_string(),
            source_version: version.to_string(),
            entry: raw.clone(),
            files,
        };
        if r.state
            .targets
            .entry(target.clone())
            .or_default()
            .insert(name.to_string(), pkg)
            .is_some()
        {
            r.problems.push(format!("{where_}: {name} is listed twice"));
        }
        r.packages += 1;
    }
}

/// Checksums of many files, on every core.
fn hash_all(base: &Path, keys: &[String]) -> Vec<std::io::Result<Checksums>> {
    let n = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(keys.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: Vec<std::sync::Mutex<Option<std::io::Result<Checksums>>>> =
        keys.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= keys.len() {
                        break;
                    }
                    *out[i].lock().expect("not poisoned") =
                        Some(Checksums::of_file(&base.join(&keys[i])));
                }
            });
        }
    });
    out.into_iter()
        .map(|m| {
            m.into_inner()
                .expect("not poisoned")
                .expect("every file hashed")
        })
        .collect()
}

/// Read the published tree under `layout` for every suite in `config`.
pub fn import(layout: &Layout, config: &Config) -> Report {
    let mut r = Report {
        state: State::new(),
        ..Report::default()
    };
    let mut want: BTreeMap<String, Checksums> = BTreeMap::new();
    for d in &config.distributions {
        let base = layout.distdir().join(&d.codename);
        for comp in &d.components {
            for arch in d.binary_architectures() {
                let p = base.join(format!("{comp}/binary-{arch}/Packages"));
                match read_index(&p) {
                    Ok(Some(t)) => import_binary(d, comp, arch, &t, &mut r, &mut want),
                    Ok(None) => r.problems.push(format!("{}: missing", p.display())),
                    Err(e) => r.problems.push(e),
                }
            }
            if d.has_source() {
                let p = base.join(format!("{comp}/source/Sources.gz"));
                match read_index(&p) {
                    Ok(Some(t)) => import_source(d, comp, &t, &mut r, &mut want),
                    Ok(None) => r.problems.push(format!("{}: missing", p.display())),
                    Err(e) => r.problems.push(e),
                }
            }
        }
    }
    // Every file in the pool, named by an index or not.
    let mut on_disk: Vec<String> = Vec::new();
    for e in walkdir::WalkDir::new(layout.pooldir()).sort_by_file_name() {
        match e {
            Ok(e) if e.file_type().is_file() => {
                if let Ok(rel) = e.path().strip_prefix(&layout.basedir) {
                    on_disk.push(rel.to_string_lossy().into_owned());
                }
            }
            Ok(e) if e.file_type().is_symlink() => {
                r.problems.push(format!(
                    "{}: a symbolic link in the pool",
                    e.path().display()
                ));
            }
            Ok(_) => {}
            Err(e) => r.problems.push(format!("reading the pool: {e}")),
        }
    }
    for k in want.keys() {
        if !layout.basedir.join(k).is_file() {
            r.problems
                .push(format!("{k}: named by an index but not in the pool"));
        }
    }
    let sums = hash_all(&layout.basedir, &on_disk);
    for (k, s) in on_disk.into_iter().zip(sums) {
        match s {
            Err(e) => r.problems.push(format!("{k}: {e}")),
            Ok(s) => {
                match want.get(&k) {
                    Some(w) if *w != s => r
                        .problems
                        .push(format!("{k}: the pool file does not match its index entry")),
                    Some(_) => {}
                    None => r.unreferenced.push(k.clone()),
                }
                r.state.files.insert(k, s);
            }
        }
    }
    r
}
