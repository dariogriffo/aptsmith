//! `Packages` index entries and files, byte for byte as reprepro writes them.

use crate::chunk;
use crate::deb::{Checksums, Deb};

/// The `Packages` entry for a `.deb` stored at `filename` in the pool.
///
/// reprepro (`binaries_complete`): `Package:` first, then the control file's
/// other fields as they were, minus the ones it sets; those go just before
/// `Description:` (or at the end) in this order: Priority, Section,
/// Filename, Size, SHA256, SHA1, MD5sum.
pub fn entry(
    chunk_text: &str,
    name: &str,
    section: &str,
    priority: &str,
    filename: &str,
    sums: &Checksums,
) -> String {
    let size = sums.size.to_string();
    let add = [
        ("Priority", Some(priority)),
        ("Section", Some(section)),
        ("Filename", Some(filename)),
        ("Size", Some(size.as_str())),
        ("SHA256", Some(sums.sha256.as_str())),
        ("SHA1", Some(sums.sha1.as_str())),
        ("MD5sum", Some(sums.md5.as_str())),
    ];
    let normal = chunk::normalize(chunk_text, "Package", name);
    chunk::replace_fields(&normal, &add, "Description", true).expect("maybe_missing is set")
}

/// The entry for a `.deb` read with `deb::read`.
pub fn entry_for(deb: &Deb, filename: &str) -> String {
    entry(
        &deb.chunk,
        deb.package(),
        deb.control.get("Section").unwrap_or_default(),
        deb.control.get("Priority").unwrap_or_default(),
        filename,
        &deb.checksums,
    )
}

/// A whole `Packages` file: entries sorted by package name (bytes), each
/// followed by an empty line.
pub fn file<'a>(entries: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut v: Vec<(&str, &str)> = entries.into_iter().collect();
    v.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut out = String::new();
    for (_, e) in v {
        out.push_str(e);
        out.push('\n');
        if !e.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}
