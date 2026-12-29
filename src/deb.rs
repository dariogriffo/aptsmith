//! Reading `.deb` files: the control paragraph and the file's checksums.
//!
//! Checks and messages follow reprepro 5.3: each refusal carries the text
//! reprepro prints and the exit status it ends with.

use std::fmt;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::control::Paragraph;

/// Size and checksums of a file, lower-case hex.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Checksums {
    pub size: u64,
    pub md5: String,
    pub sha1: String,
    pub sha256: String,
}

impl Checksums {
    /// Read the file once and compute all three hashes.
    pub fn of_file(path: &Path) -> io::Result<Checksums> {
        let mut f = File::open(path)?;
        let (mut m, mut s1, mut s2) = (Md5::new(), Sha1::new(), Sha256::new());
        let mut buf = vec![0u8; 1 << 20];
        let mut size = 0u64;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            let b = &buf[..n];
            m.update(b);
            s1.update(b);
            s2.update(b);
            size += n as u64;
        }
        Ok(Checksums {
            size,
            md5: hex::encode(m.finalize()),
            sha1: hex::encode(s1.finalize()),
            sha256: hex::encode(s2.finalize()),
        })
    }

    pub fn of_bytes(b: &[u8]) -> Checksums {
        Checksums {
            size: b.len() as u64,
            md5: hex::encode(Md5::digest(b)),
            sha1: hex::encode(Sha1::digest(b)),
            sha256: hex::encode(Sha256::digest(b)),
        }
    }
}

/// A `.deb`'s control paragraph and checksums.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deb {
    pub path: PathBuf,
    /// The control file as reprepro keeps it (see `chunk::extract`): the
    /// text the Packages entry is made from.
    pub chunk: String,
    pub control: Paragraph,
    pub checksums: Checksums,
}

impl Deb {
    pub fn package(&self) -> &str {
        self.control.get("Package").unwrap_or_default()
    }
    pub fn version(&self) -> &str {
        self.control.get("Version").unwrap_or_default()
    }
    pub fn architecture(&self) -> &str {
        self.control.get("Architecture").unwrap_or_default()
    }
    /// `Source:` without a version in parentheses, or the package name.
    pub fn source(&self) -> &str {
        match self.control.get("Source") {
            Some(s) => s.split_whitespace().next().unwrap_or(s),
            None => self.package(),
        }
    }
    /// The source version: from `Source: name (version)`, or the package's.
    pub fn source_version(&self) -> &str {
        self.control
            .get("Source")
            .and_then(|s| {
                s.split_once('(')
                    .and_then(|(_, v)| v.split_once(')'))
                    .map(|(v, _)| v.trim())
            })
            .unwrap_or_else(|| self.version())
    }
}

/// Why reprepro would refuse a `.deb`.
#[derive(Debug)]
pub enum DebError {
    Io(PathBuf, io::Error),
    NotAr(PathBuf),
    BadAr(PathBuf, String),
    NoControlTar(PathBuf),
    BadControlTar(PathBuf, String),
    NoControlFile(PathBuf),
    BadControl(PathBuf, String),
    BadControlChunk(PathBuf, crate::chunk::ChunkError),
    MissingPackage(PathBuf),
    MissingField(PathBuf, &'static str),
    ForbiddenNameChar(char, String),
    ForbiddenVersionChar(char, String),
    NoSection(String),
    NoPriority(String),
}

impl DebError {
    /// reprepro's exit status for this refusal.
    pub fn exit_code(&self) -> i32 {
        match self {
            DebError::NoControlTar(_) => 249,
            _ => 255,
        }
    }
}

fn show_char(c: char) -> String {
    if c == ' ' {
        "' '".to_string()
    } else {
        format!("0x{:02x}", c as u32)
    }
}

impl fmt::Display for DebError {
    /// The message reprepro prints.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DebError::Io(p, e) => write!(f, "Error opening '{}': {e}", p.display()),
            DebError::NotAr(p) => {
                write!(
                    f,
                    "Missing ar header '!<arch>' at the beginning of {}",
                    p.display()
                )
            }
            DebError::BadAr(p, m) => write!(f, "Error reading ar file {}: {m}", p.display()),
            DebError::NoControlTar(p) => {
                write!(
                    f,
                    "Could not find a control.tar file within '{}'!",
                    p.display()
                )
            }
            DebError::BadControlTar(p, m) => {
                write!(f, "Error reading control.tar from {}: {m}", p.display())
            }
            DebError::NoControlFile(p) => {
                write!(f, "Could not find a control file within '{}'!", p.display())
            }
            DebError::BadControl(p, m) => {
                write!(f, "Error parsing control file of {}: {m}", p.display())
            }
            DebError::BadControlChunk(p, e) => match e {
                crate::chunk::ChunkError::Empty => {
                    write!(f, "Error: Empty control file within {}!", p.display())
                }
                crate::chunk::ChunkError::OnlySpaces => {
                    write!(
                        f,
                        "Could only find spaces within control file of '{}'!",
                        p.display()
                    )
                }
                crate::chunk::ChunkError::Nul => {
                    write!(
                        f,
                        "Unexpected \\0 character within control file of '{}'!",
                        p.display()
                    )
                }
                crate::chunk::ChunkError::NotUtf8 => write!(
                    f,
                    "Control file of '{}' is not UTF-8 (aptsmith cannot keep it byte for byte)",
                    p.display()
                ),
                crate::chunk::ChunkError::DataAfterEnd => write!(
                    f,
                    "Unexpected data after ending empty line in control file of '{}'!",
                    p.display()
                ),
            },
            DebError::MissingPackage(p) => write!(f, "Missing 'Package' field in {}!", p.display()),
            DebError::MissingField(p, field) => {
                write!(f, "No {field} field in {}'s control file!", p.display())
            }
            DebError::ForbiddenNameChar(c, n) => write!(
                f,
                "Character {} not allowed in package name: '{n}'!\nTo ignore use --ignore=forbiddenchar.",
                show_char(*c)
            ),
            DebError::ForbiddenVersionChar(c, v) => write!(
                f,
                "Character {} not allowed in version: '{v}'!\nTo ignore use --ignore=forbiddenchar.",
                show_char(*c)
            ),
            DebError::NoSection(n) => write!(f, "No section given for '{n}', skipping."),
            DebError::NoPriority(n) => write!(f, "No priority given for '{n}', skipping."),
        }
    }
}

impl std::error::Error for DebError {}

/// Read and check a `.deb`, as reprepro's `includedeb` does before it looks
/// at the target suite.
pub fn read(path: &Path) -> Result<Deb, DebError> {
    let raw = read_control_bytes(path)?;
    let chunk = crate::chunk::extract(&raw)
        .map_err(|e| DebError::BadControlChunk(path.to_path_buf(), e))?;
    let control = Paragraph::parse_one(&chunk)
        .map_err(|e| DebError::BadControl(path.to_path_buf(), e.to_string()))?;
    check(path, &control)?;
    let checksums = Checksums::of_file(path).map_err(|e| DebError::Io(path.to_path_buf(), e))?;
    Ok(Deb {
        path: path.to_path_buf(),
        chunk,
        control,
        checksums,
    })
}

/// reprepro's checks on the control paragraph, in reprepro's order.
fn check(path: &Path, c: &Paragraph) -> Result<(), DebError> {
    let p = || path.to_path_buf();
    let name = c
        .get("Package")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| DebError::MissingPackage(p()))?;
    for field in ["Version", "Architecture", "Maintainer", "Description"] {
        if c.get(field).is_none_or(str::is_empty) {
            return Err(DebError::MissingField(p(), field));
        }
    }
    check_name(name)?;
    check_version(c.get("Version").unwrap_or_default())?;
    if c.get("Section").is_none_or(str::is_empty) {
        return Err(DebError::NoSection(name.to_string()));
    }
    if c.get("Priority").is_none_or(str::is_empty) {
        return Err(DebError::NoPriority(name.to_string()));
    }
    Ok(())
}

/// Package names: a lower-case letter or digit, then letters, digits,
/// `+`, `-` and `.`.
pub fn check_name(name: &str) -> Result<(), DebError> {
    for (i, c) in name.chars().enumerate() {
        let ok =
            c.is_ascii_lowercase() || c.is_ascii_digit() || (i > 0 && matches!(c, '+' | '-' | '.'));
        if !ok {
            return Err(DebError::ForbiddenNameChar(c, name.to_string()));
        }
    }
    Ok(())
}

/// Versions: letters, digits and `.+-~:`.
pub fn check_version(v: &str) -> Result<(), DebError> {
    for c in v.chars() {
        if !(c.is_ascii_alphanumeric() || ".+-~:".contains(c)) {
            return Err(DebError::ForbiddenVersionChar(c, v.to_string()));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------- ar + tar

/// The bytes of `./control` inside `control.tar*`.
fn read_control_bytes(path: &Path) -> Result<Vec<u8>, DebError> {
    let p = || path.to_path_buf();
    let f = File::open(path).map_err(|e| DebError::Io(p(), e))?;
    let mut r = BufReader::new(f);
    let mut magic = [0u8; 8];
    if r.read_exact(&mut magic).is_err() || &magic != b"!<arch>\n" {
        return Err(DebError::NotAr(p()));
    }
    loop {
        let mut hdr = [0u8; 60];
        match r.read_exact(&mut hdr) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(DebError::NoControlTar(p()));
            }
            Err(e) => return Err(DebError::Io(p(), e)),
        }
        if &hdr[58..60] != b"`\n" {
            return Err(DebError::BadAr(p(), "bad member header".into()));
        }
        let name = String::from_utf8_lossy(&hdr[0..16])
            .trim_end()
            .trim_end_matches('/')
            .to_string();
        let size: u64 = String::from_utf8_lossy(&hdr[48..58])
            .trim()
            .parse()
            .map_err(|_| DebError::BadAr(p(), format!("bad size for member {name}")))?;
        if let Some(ext) = name.strip_prefix("control.tar") {
            let mut member = vec![0u8; size as usize];
            r.read_exact(&mut member)
                .map_err(|e| DebError::Io(p(), e))?;
            return control_from_tar(path, ext, &member);
        }
        // Members are padded to an even size.
        let skip = size + (size & 1);
        r.seek(SeekFrom::Current(skip as i64))
            .map_err(|e| DebError::Io(p(), e))?;
    }
}

fn control_from_tar(path: &Path, ext: &str, data: &[u8]) -> Result<Vec<u8>, DebError> {
    let bad = |m: String| DebError::BadControlTar(path.to_path_buf(), m);
    let reader: Box<dyn Read + '_> = match ext {
        "" => Box::new(data),
        ".gz" => Box::new(flate2::read::GzDecoder::new(data)),
        ".xz" => Box::new(liblzma::read::XzDecoder::new(data)),
        ".zst" => Box::new(zstd::stream::read::Decoder::new(data).map_err(|e| bad(e.to_string()))?),
        other => return Err(bad(format!("unsupported compression control.tar{other}"))),
    };
    let mut archive = tar::Archive::new(reader);
    for entry in archive.entries().map_err(|e| bad(e.to_string()))? {
        let mut entry = entry.map_err(|e| bad(e.to_string()))?;
        let name = entry
            .path()
            .map_err(|e| bad(e.to_string()))?
            .to_string_lossy()
            .into_owned();
        if name == "./control" || name == "control" {
            let mut b = Vec::new();
            entry.read_to_end(&mut b).map_err(|e| bad(e.to_string()))?;
            return Ok(b);
        }
    }
    Err(DebError::NoControlFile(path.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for ok in ["a", "0ad", "libc6", "g++", "foo-bar.baz", "a+"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in ["UPPER", ".dot", "a_b", "-a", "+a", "aB"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        let e = check_name("UPPER").unwrap_err().to_string();
        assert_eq!(
            e,
            "Character 0x55 not allowed in package name: 'UPPER'!\nTo ignore use --ignore=forbiddenchar."
        );
    }

    #[test]
    fn versions() {
        for ok in ["1.0-1", "a1.0", "1:2:3-1", "2:1.27.0-1~griffo"] {
            assert!(check_version(ok).is_ok(), "{ok}");
        }
        let e = check_version("1.0 -1").unwrap_err().to_string();
        assert_eq!(
            e,
            "Character ' ' not allowed in version: '1.0 -1'!\nTo ignore use --ignore=forbiddenchar."
        );
    }

    #[test]
    fn checksums() {
        let c = Checksums::of_bytes(b"");
        assert_eq!(c.md5, "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(c.sha1, "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            c.sha256,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }
}
