//! The state of a repository, kept in `db/` in place of reprepro's
//! BerkeleyDB files: which file each pool path holds, and which package
//! version each part of each suite holds.
//!
//! The whole state is small, so it is loaded into memory at the start of a
//! command and written back at the end: to a temporary file first, then
//! renamed over the old one, so an interrupted command leaves the previous
//! state whole.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::deb::Checksums;

/// The file aptsmith keeps its state in, inside `db/`.
pub const STATE_FILE: &str = "aptsmith-state.json";
/// Present while a command runs.
pub const LOCK_FILE: &str = "aptsmith.lock";
/// Bumped whenever the format changes; older files are refused.
pub const FORMAT: u32 = 1;

/// One package in one part of a suite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    pub version: String,
    /// Source package name and version, for `removesrc` and `listfilter`.
    pub source: String,
    pub source_version: String,
    /// The index entry, exactly as written to Packages or Sources.
    pub entry: String,
    /// Pool files this package uses.
    pub files: Vec<String>,
}

/// Everything aptsmith knows about one repository.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub format: u32,
    /// Every pool file reprepro would know about, with its checksums.
    pub files: BTreeMap<String, Checksums>,
    /// `"<codename>|<component>|<architecture or 'source'>"` → package name →
    /// package. Names sort by bytes, the order indices are written in.
    pub targets: BTreeMap<String, BTreeMap<String, Package>>,
}

/// A part of a suite: reprepro's "target" identifier.
pub fn target_id(codename: &str, component: &str, arch: &str) -> String {
    format!("{codename}|{component}|{arch}")
}

impl State {
    pub fn new() -> State {
        State {
            format: FORMAT,
            ..State::default()
        }
    }

    /// Load `<dbdir>/aptsmith-state.json`, or a new empty state if there is
    /// none yet.
    pub fn load(dbdir: &Path) -> Result<State, String> {
        let p = dbdir.join(STATE_FILE);
        let text = match fs::read(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::new()),
            Err(e) => return Err(format!("Cannot read {}: {e}", p.display())),
        };
        let s: State = serde_json::from_slice(&text)
            .map_err(|e| format!("Cannot parse {}: {e}", p.display()))?;
        if s.format != FORMAT {
            return Err(format!(
                "{} has format {}, this aptsmith reads format {FORMAT}",
                p.display(),
                s.format
            ));
        }
        Ok(s)
    }

    /// Write the state: temporary file, flushed to disk, renamed over the
    /// old one.
    pub fn save(&self, dbdir: &Path) -> Result<(), String> {
        fs::create_dir_all(dbdir).map_err(|e| format!("Cannot create {}: {e}", dbdir.display()))?;
        let p = dbdir.join(STATE_FILE);
        let tmp = dbdir.join(format!("{STATE_FILE}.new"));
        let body = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let mut f =
            fs::File::create(&tmp).map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
        f.write_all(&body)
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("Cannot write {}: {e}", tmp.display()))?;
        drop(f);
        fs::rename(&tmp, &p).map_err(|e| format!("Cannot replace {}: {e}", p.display()))?;
        if let Ok(d) = fs::File::open(dbdir) {
            let _ = d.sync_all();
        }
        Ok(())
    }

    /// How many packages, in any target, use `filekey`.
    pub fn is_used(&self, filekey: &str) -> bool {
        self.targets
            .values()
            .flat_map(|t| t.values())
            .any(|p| p.files.iter().any(|f| f == filekey))
    }

    /// Every pool file in use.
    pub fn used_files(&self) -> BTreeSet<&str> {
        self.targets
            .values()
            .flat_map(|t| t.values())
            .flat_map(|p| p.files.iter().map(String::as_str))
            .collect()
    }
}

/// Holds an exclusive lock on `<dbdir>/aptsmith.lock` while a command
/// runs. The kernel drops the lock when the process ends, however it ends,
/// so a killed run never leaves the repository locked.
pub struct Lock {
    _file: fs::File,
}

impl Lock {
    pub fn take(dbdir: &Path) -> Result<Lock, String> {
        fs::create_dir_all(dbdir).map_err(|e| format!("Cannot create {}: {e}", dbdir.display()))?;
        let path = dbdir.join(LOCK_FILE);
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("Could not acquire lock '{}': {e}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Lock { _file: file }),
            Err(fs::TryLockError::WouldBlock) => Err(format!(
                "Could not acquire lock: '{}' is held by another aptsmith.",
                path.display()
            )),
            Err(fs::TryLockError::Error(e)) => {
                Err(format!("Could not acquire lock '{}': {e}", path.display()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_and_load() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(State::load(d.path()).unwrap(), State::new());
        let mut s = State::new();
        s.files.insert(
            "pool/main/a/a/a_1_amd64.deb".into(),
            Checksums {
                size: 1,
                md5: "m".into(),
                sha1: "s".into(),
                sha256: "t".into(),
            },
        );
        s.targets
            .entry(target_id("trixie", "main", "amd64"))
            .or_default()
            .insert(
                "a".into(),
                Package {
                    version: "1".into(),
                    source: "a".into(),
                    source_version: "1".into(),
                    entry: "Package: a\n".into(),
                    files: vec!["pool/main/a/a/a_1_amd64.deb".into()],
                },
            );
        s.save(d.path()).unwrap();
        assert_eq!(State::load(d.path()).unwrap(), s);
        assert!(s.is_used("pool/main/a/a/a_1_amd64.deb"));
        assert!(!d.path().join(format!("{STATE_FILE}.new")).exists());
    }

    #[test]
    fn refuses_other_formats_and_garbage() {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join(STATE_FILE),
            r#"{"format":99,"files":{},"targets":{}}"#,
        )
        .unwrap();
        assert!(State::load(d.path()).unwrap_err().contains("format 99"));
        fs::write(d.path().join(STATE_FILE), "{half").unwrap();
        assert!(State::load(d.path()).unwrap_err().contains("Cannot parse"));
    }

    #[test]
    fn a_half_written_save_is_ignored() {
        let d = tempfile::tempdir().unwrap();
        let mut s = State::new();
        s.files.insert(
            "pool/x".into(),
            Checksums {
                size: 1,
                md5: "m".into(),
                sha1: "s".into(),
                sha256: "t".into(),
            },
        );
        s.save(d.path()).unwrap();
        // A run killed while saving leaves only the temporary file.
        fs::write(
            d.path().join(format!("{STATE_FILE}.new")),
            "{\"format\":1,\"fi",
        )
        .unwrap();
        assert_eq!(State::load(d.path()).unwrap(), s);
    }

    #[test]
    fn lock_is_exclusive() {
        let d = tempfile::tempdir().unwrap();
        let l = Lock::take(d.path()).unwrap();
        assert!(Lock::take(d.path()).is_err());
        drop(l);
        assert!(Lock::take(d.path()).is_ok());
    }
}
