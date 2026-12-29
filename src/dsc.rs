//! Reading `.dsc` files the way reprepro's `includedsc` does, including
//! where it finds Section and Priority when the `.dsc` has none: the first
//! paragraph of `debian/control` inside the `.debian.tar*` (or, for a native
//! package, the `.tar*`).
//!
//! Only unsigned `.dsc` files, and `3.0` formats, are handled: the mirror has
//! no other. Anything else is refused with a message saying so.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::checks;
use crate::chunk::{self, ChunkError};
use crate::deb::Checksums;

/// One file a `.dsc` lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DscFile {
    pub name: String,
    pub checksums: Checksums,
}

/// A source package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dsc {
    pub path: PathBuf,
    /// The `.dsc` text as reprepro keeps it.
    pub chunk: String,
    pub name: String,
    pub version: String,
    pub section: String,
    pub priority: String,
    /// The `.dsc` itself first, then the files it lists, in its order.
    pub files: Vec<DscFile>,
}

impl Dsc {
    /// The `.dsc`'s own name in the pool: `<name>_<version without epoch>.dsc`.
    pub fn dsc_file_name(&self) -> String {
        dsc_file_name(&self.name, &self.version)
    }
}

pub fn dsc_file_name(name: &str, version: &str) -> String {
    let v = version.split_once(':').map_or(version, |(_, v)| v);
    format!("{name}_{v}.dsc")
}

/// First line of a field, trimmed (reprepro's `chunk_getvalue`).
pub fn value<'a>(chunk_text: &'a str, name: &str) -> Option<&'a str> {
    chunk::fields(chunk_text)
        .into_iter()
        .find(|f| chunk::is_field(f, name))
        .map(|f| {
            let v = &f[name.len() + 1..];
            let v = v.split('\n').next().unwrap_or("");
            v.trim_start_matches([' ', '\t']).trim_end()
        })
}

/// The continuation lines of a field (reprepro's `chunk_getextralinelist`).
fn extra_lines<'a>(chunk_text: &'a str, name: &str) -> Option<Vec<&'a str>> {
    chunk::fields(chunk_text)
        .into_iter()
        .find(|f| chunk::is_field(f, name))
        .map(|f| {
            f.split('\n')
                .skip(1)
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect()
        })
}

/// reprepro's exit status for an error opening a file: 256 - errno.
pub fn errno_status(e: &std::io::Error) -> u8 {
    e.raw_os_error()
        .map_or(255, |n| (256 - n).clamp(1, 255) as u8)
}

/// An I/O error's text without Rust's " (os error N)" suffix, as
/// strerror(3) gives it.
pub fn strerror(e: &std::io::Error) -> String {
    let t = e.to_string();
    t.split(" (os error").next().unwrap_or(&t).to_string()
}

/// Like [`read`], with the exit status reprepro gives the error.
pub fn read_with_status(path: &Path) -> Result<Dsc, (String, u8)> {
    match fs::read(path) {
        Err(e) => Err((
            format!("Error opening '{}': {}", path.display(), strerror(&e)),
            errno_status(&e),
        )),
        Ok(_) => read(path).map_err(|m| (m, 255)),
    }
}

/// Read a `.dsc` and everything reprepro takes from it. Errors are the
/// messages reprepro prints.
pub fn read(path: &Path) -> Result<Dsc, String> {
    let p = path.display().to_string();
    let raw = fs::read(path).map_err(|e| format!("Error opening '{p}': {}", strerror(&e)))?;
    if raw.is_empty() {
        return Err(format!("Unexpected empty file '{p}'!"));
    }
    let first = raw
        .iter()
        .find(|c| !matches!(c, b' ' | b'\t' | b'\r' | b'\n'));
    if first == Some(&b'-') {
        return Err(format!(
            "'{p}' is signed: aptsmith does not read signed .dsc files"
        ));
    }
    let chunk = chunk::extract_with(&raw, false).map_err(|e| match e {
        ChunkError::Empty => format!("Unexpected empty file '{p}'!"),
        ChunkError::OnlySpaces => format!("Could only find spaces within '{p}'!"),
        ChunkError::Nul | ChunkError::DataAfterEnd => {
            format!("Error parsing '{p}': Seems not to be signed but has spurious empty line.")
        }
        ChunkError::NotUtf8 => format!("'{p}' is not UTF-8: aptsmith cannot keep it byte for byte"),
    })?;

    let name = value(&chunk, "Source")
        .map(|v| v.split([' ', '\t', '(']).next().unwrap_or("").to_string())
        .ok_or_else(|| format!("Missing 'Source' field in {p}!"))?;
    for f in ["Format", "Maintainer"] {
        if value(&chunk, f).is_none() {
            return Err(format!("Missing '{f}' field in {p}!"));
        }
    }
    let format = value(&chunk, "Format").unwrap_or_default();
    if !format.starts_with("3.0 ") {
        return Err(format!(
            "'{p}' has Format {format}: aptsmith only handles 3.0 formats"
        ));
    }
    let version = value(&chunk, "Version")
        .ok_or_else(|| format!("Cannot find 'Version' field in {p}!"))?
        .to_string();

    // Files, then the extra checksums, merged by file name.
    let files_lines =
        extra_lines(&chunk, "Files").ok_or_else(|| format!("Missing 'Files' field in '{p}'!"))?;
    let mut files: Vec<DscFile> = Vec::new();
    for l in files_lines {
        let (hash, size, fname) = split_line(l, &p)?;
        files.push(DscFile {
            name: fname.to_string(),
            checksums: Checksums {
                size,
                md5: hash.to_string(),
                sha1: String::new(),
                sha256: String::new(),
            },
        });
    }
    for (field, sha1) in [("Checksums-Sha1", true), ("Checksums-Sha256", false)] {
        for l in extra_lines(&chunk, field).unwrap_or_default() {
            let (hash, size, fname) = split_line(l, &p)?;
            let f = files.iter_mut().find(|f| f.name == fname).ok_or_else(|| {
                format!("'{fname}' is listed in {field} but not in Files of '{p}'")
            })?;
            if f.checksums.size != size {
                return Err(format!("Size mismatch for '{fname}' in '{p}'"));
            }
            if sha1 {
                f.checksums.sha1 = hash.to_string();
            } else {
                f.checksums.sha256 = hash.to_string();
            }
        }
    }
    if let Some(f) = files
        .iter()
        .find(|f| f.checksums.sha1.is_empty() || f.checksums.sha256.is_empty())
    {
        return Err(format!(
            "'{}' has no SHA1 or SHA256 in '{p}': aptsmith needs both",
            f.name
        ));
    }

    checks::source_name(&name)?;
    checks::version(&version)?;
    for f in &files {
        checks::file_name(&f.name)?;
    }

    let mut section = value(&chunk, "Section").map(str::to_string);
    let mut priority = value(&chunk, "Priority").map(str::to_string);
    if section.is_none() || priority.is_none() {
        let dir = path.parent().unwrap_or(Path::new("."));
        if let Some((s, pr)) = control_from_tarballs(dir, &files)? {
            section = section.or(s);
            priority = priority.or(pr);
        }
    }
    let (section, priority) = match (section, priority) {
        (None, None) => {
            return Err(format!(
                "No section and no priority for '{name}', skipping."
            ));
        }
        (None, _) => return Err(format!("No section for '{name}', skipping.")),
        (_, None) => return Err(format!("No priority for '{name}', skipping.")),
        (Some(s), Some(p)) => (s, p),
    };

    let own = Checksums::of_bytes(&raw);
    let mut all = vec![DscFile {
        name: dsc_file_name(&name, &version),
        checksums: own,
    }];
    all.extend(files);
    Ok(Dsc {
        path: path.to_path_buf(),
        chunk,
        name,
        version,
        section,
        priority,
        files: all,
    })
}

fn split_line<'a>(l: &'a str, p: &str) -> Result<(&'a str, u64, &'a str), String> {
    let parts: Vec<&str> = l.split_whitespace().collect();
    if parts.len() != 3 {
        return Err(format!("Malformed line in '{p}': '{l}'"));
    }
    let size = parts[1]
        .parse()
        .map_err(|_| format!("Malformed size in '{p}': '{l}'"))?;
    Ok((parts[0], size, parts[2]))
}

/// Section and Priority found in a `debian/control`, each maybe missing.
type Found = (Option<String>, Option<String>);

/// Strip a compression suffix: `(base, compression)`.
fn compression(name: &str) -> (&str, &str) {
    for ext in [".gz", ".xz", ".bz2", ".lzma", ".zst"] {
        if let Some(b) = name.strip_suffix(ext) {
            return (b, ext);
        }
    }
    (name, "")
}

/// Section and Priority from `debian/control`, looked for as reprepro does:
/// the `.debian.tar*` first, otherwise the last `.tar*` listed.
fn control_from_tarballs(dir: &Path, files: &[DscFile]) -> Result<Option<Found>, String> {
    let mut debian_tar = None;
    let mut tar = None;
    for f in files {
        let (base, _) = compression(&f.name);
        if base.ends_with(".dsc") || base.ends_with(".asc") {
            continue;
        } else if base.ends_with(".diff") {
            return Err(format!(
                "'{}': .diff sources (format 1.0) are not handled by aptsmith",
                f.name
            ));
        } else if base.ends_with(".debian.tar") {
            debian_tar = Some(f.name.as_str());
        } else if base.ends_with(".tar") {
            tar = Some(f.name.as_str());
        } else {
            // reprepro gives up looking (no message) on any other file.
            return Ok(None);
        }
    }
    // The .debian.tar first; the .tar only when debian/control was not in it.
    for name in [debian_tar, tar].into_iter().flatten() {
        // reprepro stops looking, silently, at a file that is not there.
        if !dir.join(name).is_file() {
            return Ok(None);
        }
        if let Some(found) = control_in_tar(&dir.join(name))? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// `debian/control` or `<dir>/debian/control` in a tarball.
fn control_in_tar(path: &Path) -> Result<Option<Found>, String> {
    let p = path.display().to_string();
    let file = fs::File::open(path).map_err(|e| format!("Error opening '{p}': {e}"))?;
    let reader: Box<dyn Read> = match compression(&p).1 {
        ".gz" => Box::new(flate2::read::MultiGzDecoder::new(file)),
        ".xz" => Box::new(liblzma::read::XzDecoder::new(file)),
        ".zst" => Box::new(zstd::stream::read::Decoder::new(file).map_err(|e| e.to_string())?),
        "" => Box::new(file),
        other => {
            return Err(format!(
                "'{p}': {other} compression is not handled by aptsmith"
            ));
        }
    };
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|e| format!("Error reading {p}: {e}"))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| format!("Error reading {p}: {e}"))?;
        let name = entry
            .path()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned();
        let name = name.strip_prefix("./").unwrap_or(&name);
        let is_control = name == "debian/control"
            || name
                .split_once('/')
                .is_some_and(|(_, rest)| rest == "debian/control");
        if !is_control {
            continue;
        }
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("Error reading {p}: {e}"))?;
        // Only the first paragraph counts, and an unusable file still ends
        // the search.
        let Ok((first, _)) = chunk::extract_first(&buf, true) else {
            return Ok(Some((None, None)));
        };
        return Ok(Some((
            value(&first, "Section").map(str::to_string),
            value(&first, "Priority").map(str::to_string),
        )));
    }
    Ok(None)
}
