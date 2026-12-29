//! `Sources` index entries and files, byte for byte as reprepro writes them.

use crate::chunk;
use crate::dsc::{Dsc, DscFile};

/// `"\n <hash> <size> <name>"` per file, as reprepro lists them.
fn file_lines(files: &[DscFile], hash: impl Fn(&DscFile) -> &str) -> String {
    let mut s = String::new();
    for f in files {
        s.push_str(&format!("\n {} {} {}", hash(f), f.checksums.size, f.name));
    }
    s
}

/// The `Sources` entry of a source package stored in `directory`.
///
/// reprepro (`sources_complete`): `Package:` first, `Source:` and `Status:`
/// dropped, and just before `Files:` (or at the end): Priority, Section,
/// Directory, Files, Checksums-Sha1, Checksums-Sha256. `files` holds the
/// `.dsc` first.
pub fn entry(
    chunk_text: &str,
    name: &str,
    section: &str,
    priority: &str,
    directory: &str,
    files: &[DscFile],
) -> String {
    let md5 = file_lines(files, |f| &f.checksums.md5);
    let sha1 = file_lines(files, |f| &f.checksums.sha1);
    let sha256 = file_lines(files, |f| &f.checksums.sha256);
    let add = [
        ("Priority", Some(priority)),
        ("Section", Some(section)),
        ("Status", None),
        ("Directory", Some(directory)),
        ("Files", Some(md5.as_str())),
        ("Source", None),
        ("Checksums-Sha1", Some(sha1.as_str())),
        ("Checksums-Sha256", Some(sha256.as_str())),
    ];
    let normal = chunk::normalize(chunk_text, "Package", name);
    chunk::replace_fields(&normal, &add, "Files", true).expect("maybe_missing is set")
}

/// The entry for a `.dsc` read with `dsc::read`, in `component`.
pub fn entry_for(dsc: &Dsc, component: &str) -> String {
    entry(
        &dsc.chunk,
        &dsc.name,
        &dsc.section,
        &dsc.priority,
        &crate::pool::source_dir(component, &dsc.name),
        &dsc.files,
    )
}
