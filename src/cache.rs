//! What aptsmith learnt from each staged `.deb`: its control paragraph and
//! checksums, kept in `db/aptsmith-cache.json` so the next command (and the
//! next run) does not read the file again.
//!
//! An entry is used only while the file is the very same one: same device,
//! inode, size, modification and change times. Writing to a file, or
//! replacing it, changes the change time, so a stale entry is never used.
//! The cache only saves work: deleting it changes nothing but speed.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::deb::{self, Checksums, Deb, DebError};

pub const CACHE_FILE: &str = "aptsmith-cache.json";
const FORMAT: u32 = 1;

/// The identity of a file on disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: i64,
    mtime_ns: i64,
    ctime: i64,
    ctime_ns: i64,
}

impl Identity {
    fn of(path: &Path) -> std::io::Result<Identity> {
        let m = fs::metadata(path)?;
        Ok(Identity {
            dev: m.dev(),
            ino: m.ino(),
            size: m.size(),
            mtime: m.mtime(),
            mtime_ns: m.mtime_nsec(),
            ctime: m.ctime(),
            ctime_ns: m.ctime_nsec(),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    id: Identity,
    chunk: String,
    sums: Checksums,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct OnDisk {
    format: u32,
    entries: HashMap<String, Entry>,
}

/// The cache for one command.
#[derive(Debug, Default)]
pub struct Cache {
    entries: HashMap<String, Entry>,
    used: HashSet<String>,
    changed: bool,
}

impl Cache {
    /// Load `<dbdir>/aptsmith-cache.json`; a missing, damaged or older
    /// cache is an empty one.
    pub fn load(dbdir: &Path) -> Cache {
        let entries = fs::read(dbdir.join(CACHE_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice::<OnDisk>(&b).ok())
            .filter(|d| d.format == FORMAT)
            .map(|d| d.entries)
            .unwrap_or_default();
        Cache {
            entries,
            ..Cache::default()
        }
    }

    /// Read a `.deb`, or take what an earlier read found if the file is
    /// unchanged. Refused files are not cached.
    pub fn deb(&mut self, path: &Path) -> Result<Deb, DebError> {
        let key = path.to_string_lossy().into_owned();
        let id = Identity::of(path).ok();
        if let Some(id) = &id
            && let Some(e) = self.entries.get(&key)
            && e.id == *id
        {
            self.used.insert(key);
            return deb::from_parts(path, e.chunk.clone(), e.sums.clone());
        }
        let d = deb::read(path)?;
        // Only cache what was read from a file that did not change meanwhile.
        if let Some(id) = id
            && Identity::of(path).ok().as_ref() == Some(&id)
        {
            self.entries.insert(
                key.clone(),
                Entry {
                    id,
                    chunk: d.chunk.clone(),
                    sums: d.checksums.clone(),
                },
            );
            self.used.insert(key);
            self.changed = true;
        }
        Ok(d)
    }

    /// Save, if anything was learnt. Entries for files that are gone are
    /// dropped. Errors only cost speed, so they are ignored.
    pub fn save(mut self, dbdir: &Path) {
        if !self.changed {
            return;
        }
        let used = std::mem::take(&mut self.used);
        self.entries
            .retain(|k, _| used.contains(k) || Path::new(k).exists());
        let data = OnDisk {
            format: FORMAT,
            entries: self.entries,
        };
        let Ok(bytes) = serde_json::to_vec(&data) else {
            return;
        };
        let tmp = dbdir.join(format!("{CACHE_FILE}.new"));
        if fs::write(&tmp, bytes).is_ok() {
            let _ = fs::rename(&tmp, dbdir.join(CACHE_FILE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_changes_when_the_file_does() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x");
        fs::write(&f, "one").unwrap();
        let a = Identity::of(&f).unwrap();
        assert_eq!(a, Identity::of(&f).unwrap());
        // Same size, rewritten in place: the change time moves.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&f, "two").unwrap();
        assert_ne!(a, Identity::of(&f).unwrap());
    }
}
