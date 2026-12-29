//! Control "chunks" as reprepro handles them: raw text, edited field by
//! field without touching the bytes of the fields it keeps.
//!
//! The rules follow reprepro 5.3 (`chunks.c`): a field starts at a line that
//! does not begin with a space or tab, continuation lines belong to it, and
//! field names match without regard to case.

/// Why a control file cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChunkError {
    Empty,
    OnlySpaces,
    Nul,
    DataAfterEnd,
    /// Not something reprepro refuses: aptsmith only handles UTF-8.
    NotUtf8,
}

/// Clean a control file the way reprepro does before storing it: leading
/// blank space and leading `#` comment lines go, every `\r` goes, and the
/// text ends at the first empty line, which must be the end of the file.
pub fn extract(raw: &[u8]) -> Result<String, ChunkError> {
    extract_with(raw, true)
}

/// As `extract`; `comments` says whether leading `#` lines are skipped
/// (control files: yes; `.dsc` files: no).
pub fn extract_with(raw: &[u8], comments: bool) -> Result<String, ChunkError> {
    let (text, after) = extract_first(raw, comments)?;
    if after < raw.len() {
        return Err(if raw[after] == 0 {
            ChunkError::Nul
        } else {
            ChunkError::DataAfterEnd
        });
    }
    Ok(text)
}

/// The first paragraph, cleaned as `extract` does, and the offset of what
/// follows it; whatever follows is not looked at.
pub fn extract_first(raw: &[u8], comments: bool) -> Result<(String, usize), ChunkError> {
    if raw.is_empty() {
        return Err(ChunkError::Empty);
    }
    let len = raw.len();
    let ws = |c: u8| matches!(c, b' ' | b'\t' | b'\r' | b'\n');
    let mut s = 0;
    while s < len && ws(raw[s]) {
        s += 1;
    }
    while comments && s < len && raw[s] == b'#' {
        while s < len && raw[s] != b'\n' {
            s += 1;
        }
        while s < len && ws(raw[s]) {
            s += 1;
        }
    }
    let mut out = Vec::with_capacity(len);
    let mut e = s;
    let mut next = None;
    while e < len && raw[e] != 0 {
        match raw[e] {
            b'\r' => e += 1,
            b'\n' => {
                out.push(b'\n');
                e += 1;
                let mut n = e;
                while n < len && raw[n] == b'\r' {
                    n += 1;
                }
                if n < len && raw[n] == b'\n' {
                    next = Some(n);
                    break;
                }
                e = n;
            }
            c => {
                out.push(c);
                e += 1;
            }
        }
    }
    let after = match next {
        None => e,
        Some(mut n) => {
            n += 1;
            while n < len && (raw[n] == b'\n' || raw[n] == b'\r') {
                n += 1;
            }
            n
        }
    };
    if out.is_empty() {
        return Err(ChunkError::OnlySpaces);
    }
    // reprepro copies bytes. aptsmith keeps text, so a control file that is
    // not UTF-8 is refused rather than altered.
    String::from_utf8(out)
        .map(|t| (t, after))
        .map_err(|_| ChunkError::NotUtf8)
}

/// Split a chunk into its fields, each with its continuation lines and the
/// newline that ends it (the last one may lack it). Stops at an empty line.
pub fn fields(chunk: &str) -> Vec<&str> {
    let b = chunk.as_bytes();
    let mut out = Vec::new();
    let mut c = 0;
    while c < b.len() && b[c] != b'\n' {
        let start = c;
        loop {
            while c < b.len() && b[c] != b'\n' {
                c += 1;
            }
            if c >= b.len() {
                break;
            }
            c += 1;
            if !(c < b.len() && (b[c] == b' ' || b[c] == b'\t')) {
                break;
            }
        }
        if c > start {
            out.push(&chunk[start..c]);
        }
    }
    out
}

/// Whether a raw field is called `name` (any case).
pub fn is_field(raw: &str, name: &str) -> bool {
    raw.len() > name.len()
        && raw.as_bytes()[name.len()] == b':'
        && raw[..name.len()].eq_ignore_ascii_case(name)
}

/// reprepro's `chunk_normalize`: `<name>: <value>` first, every other field
/// called `<name>` removed, the rest as they were.
pub fn normalize(chunk: &str, name: &str, value: &str) -> String {
    let mut out = format!("{name}: {value}\n");
    for f in fields(chunk) {
        if !is_field(f, name) {
            out.push_str(f);
        }
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// reprepro's `chunk_replacefields`: drop every field named in `add`, and
/// write `add` in order just before the field called `before`; when there is
/// no such field and `maybe_missing` is set, write them at the end. A `None`
/// value only deletes the field.
///
/// Returns `None` when `before` is missing and `maybe_missing` is not set.
pub fn replace_fields(
    chunk: &str,
    add: &[(&str, Option<&str>)],
    before: &str,
    maybe_missing: bool,
) -> Option<String> {
    let mut out = String::with_capacity(chunk.len() + 256);
    let mut added = false;
    let write_all = |out: &mut String| {
        for (k, v) in add {
            let Some(v) = v else { continue };
            out.push_str(k);
            out.push_str(": ");
            out.push_str(v);
            out.push('\n');
        }
    };
    for f in fields(chunk) {
        if !added && is_field(f, before) {
            write_all(&mut out);
            added = true;
        }
        if !add.iter().any(|(k, _)| is_field(f, k)) {
            out.push_str(f);
        }
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !added {
        if !maybe_missing {
            return None;
        }
        write_all(&mut out);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_cleans_like_reprepro() {
        let raw = b"\n\n# comment\n  \n# another\nPackage: a\r\nVersion: 1\n Desc\n\n\n";
        assert_eq!(extract(raw).unwrap(), "Package: a\nVersion: 1\n Desc\n");
        assert_eq!(extract(b"Package: a").unwrap(), "Package: a");
        assert_eq!(extract(b""), Err(ChunkError::Empty));
        assert_eq!(extract(b" \n\r\n"), Err(ChunkError::OnlySpaces));
        assert_eq!(extract(b"A: 1\n\nB: 2\n"), Err(ChunkError::DataAfterEnd));
        assert_eq!(extract(b"A: 1\n\0"), Err(ChunkError::Nul));
        // Trailing spaces on a line stay.
        assert_eq!(extract(b"A: 1  \n").unwrap(), "A: 1  \n");
    }

    #[test]
    fn splits_fields() {
        let c = "A: 1\nB: two\n more\n\tand more\nC: 3";
        assert_eq!(fields(c), ["A: 1\n", "B: two\n more\n\tand more\n", "C: 3"]);
        assert!(is_field("b: x\n", "B"));
        assert!(!is_field("Bb: x\n", "B"));
        assert!(!is_field("B", "B"));
    }

    #[test]
    fn normalize_puts_name_first() {
        let c = "Source: s\npackage: a\nVersion: 1\n";
        assert_eq!(
            normalize(c, "Package", "a"),
            "Package: a\nSource: s\nVersion: 1\n"
        );
        assert_eq!(
            normalize("Version: 1", "Package", "a"),
            "Package: a\nVersion: 1\n"
        );
    }

    #[test]
    fn replace_before_description() {
        let c = "Package: a\nSection: x\nStatus: s\nDescription: d\n long\nHomepage: h\n";
        let add = [
            ("Priority", Some("optional")),
            ("Section", Some("utils")),
            ("Status", None),
            ("Filename", Some("f")),
        ];
        assert_eq!(
            replace_fields(c, &add, "Description", true).unwrap(),
            "Package: a\nPriority: optional\nSection: utils\nFilename: f\nDescription: d\n long\nHomepage: h\n"
        );
        // No Description: at the end, or refused.
        assert_eq!(
            replace_fields("Package: a\n", &add, "Description", true).unwrap(),
            "Package: a\nPriority: optional\nSection: utils\nFilename: f\n"
        );
        assert_eq!(
            replace_fields("Package: a\n", &add, "Description", false),
            None
        );
    }
}
