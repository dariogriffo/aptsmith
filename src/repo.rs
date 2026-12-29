//! One command's work on a repository: the pool, the state and the rules
//! reprepro follows when it includes, replaces and forgets packages.
//!
//! Rules, from reprepro 5.3 (`checkindeb.c`, `checkindsc.c`, `files.c`,
//! `target.c`, `pool.c`, `main.c`):
//! - A file goes into the pool once, by copy. Including a file again is
//!   fine only if it is the same; a different file under the same pool
//!   path is refused.
//! - Each part of a suite keeps one version per package. A version not
//!   newer than the one there is skipped, with a message, not an error.
//! - After the command: files copied in but used by nothing are deleted;
//!   files that lost their last use are deleted too, unless the command had
//!   an error, in which case they stay (and reprepro says so).
//! - The first error decides the exit status; later work still happens.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::conf::{Config, Distribution, Layout};
use crate::db::{Package, State, target_id};
use crate::deb::{self, Checksums};
use crate::version::Version;
use crate::{dsc, packages, pool, sources};

/// reprepro's error codes, as exit statuses.
pub mod code {
    pub const ERROR: u8 = 255;
    pub const WRONG_MD5: u8 = 254;
    pub const EXIST: u8 = 252;
    pub const MISSING: u8 = 249;
}

/// A command in progress.
pub struct Session<'a> {
    pub layout: &'a Layout,
    pub config: &'a Config,
    pub state: State,
    /// Pool files this command copied in.
    added: BTreeSet<String>,
    /// Pool files that lost a use during this command.
    dereferenced: BTreeSet<String>,
    /// First error's exit status.
    error: Option<u8>,
}

impl<'a> Session<'a> {
    pub fn new(layout: &'a Layout, config: &'a Config, state: State) -> Session<'a> {
        Session {
            layout,
            config,
            state,
            added: BTreeSet::new(),
            dereferenced: BTreeSet::new(),
            error: None,
        }
    }

    /// Record an error; only the first one decides the exit status.
    pub fn fail(&mut self, code: u8) {
        self.error.get_or_insert(code);
    }

    pub fn failed(&self) -> bool {
        self.error.is_some()
    }

    pub fn distribution(&mut self, codename: &str) -> Option<&'a Distribution> {
        let d = self.config.distribution(codename);
        if d.is_none() {
            eprintln!(
                "No distribution definition of '{codename}' found in '{}/distributions'!",
                self.layout.confdir.display()
            );
            self.fail(code::ERROR);
        }
        d
    }

    fn pool_path(&self, filekey: &str) -> PathBuf {
        self.layout.basedir.join(filekey)
    }

    // ------------------------------------------------------------- the pool

    /// reprepro's `files_preinclude`: make sure `filekey` holds the file at
    /// `src`, copying it in if the pool does not have it yet.
    fn preinclude(&mut self, src: &Path, shown: &str, filekey: &str) -> Result<Checksums, u8> {
        if let Some(known) = self.state.files.get(filekey).cloned() {
            let real = Checksums::of_file(src).map_err(|e| self.open_error(src, &e))?;
            if known != real {
                eprintln!(
                    "ERROR: '{shown}' cannot be included as '{filekey}'.\n\
                     Already existing files can only be included again, if they are the same, but:"
                );
                print_differences(&known, &real);
                return Err(code::WRONG_MD5);
            }
            return Ok(known);
        }
        let sums = self.copy_in(src, filekey)?;
        Ok(sums)
    }

    /// Copy `src` to the pool under `filekey`, and remember it.
    fn copy_in(&mut self, src: &Path, filekey: &str) -> Result<Checksums, u8> {
        let dst = self.pool_path(filekey);
        if dst.exists() {
            eprintln!("File '{}' does already exist!", dst.display());
            return Err(code::EXIST);
        }
        if let Some(dir) = dst.parent() {
            fs::create_dir_all(dir).map_err(|e| {
                eprintln!("Error creating '{}': {e}", dir.display());
                code::ERROR
            })?;
        }
        let tmp = PathBuf::from(format!("{}.aptsmith-new", dst.display()));
        if let Err(e) = fs::copy(src, &tmp) {
            let _ = fs::remove_file(&tmp);
            return Err(self.open_error(src, &e));
        }
        let sums = Checksums::of_file(&tmp).map_err(|e| self.open_error(&tmp, &e))?;
        fs::rename(&tmp, &dst).map_err(|e| {
            eprintln!("Error moving '{}' into place: {e}", dst.display());
            code::ERROR
        })?;
        self.state.files.insert(filekey.to_string(), sums.clone());
        self.added.insert(filekey.to_string());
        Ok(sums)
    }

    fn open_error(&self, p: &Path, e: &std::io::Error) -> u8 {
        match e.raw_os_error() {
            Some(n) => {
                let text = e.to_string();
                let text = text.split(" (os error").next().unwrap_or(&text).to_string();
                eprintln!("Error {n} opening {}: {text}", p.display());
                (256 - n).clamp(1, 255) as u8
            }
            None => {
                eprintln!("Error opening {}: {e}", p.display());
                code::ERROR
            }
        }
    }

    /// Delete a pool file and the folders it leaves empty, up to `pool/`.
    fn delete_pool_file(&mut self, filekey: &str) {
        let p = self.pool_path(filekey);
        if let Err(e) = fs::remove_file(&p)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("Error deleting '{}': {e}", p.display());
            self.fail(code::ERROR);
            return;
        }
        self.state.files.remove(filekey);
        let pool = self.layout.pooldir();
        let mut dir = p.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if d == pool || !d.starts_with(&pool) || fs::remove_dir(&d).is_err() {
                break;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
    }

    // --------------------------------------------------------- the targets

    /// Put `pkg` called `name` into `target`, unless the version there is the
    /// same or newer. Returns whether it went in.
    fn add_to_target(&mut self, target: &str, name: &str, pkg: Package) -> bool {
        let new_v = Version::parse(&pkg.version);
        if let Some(old) = self.state.targets.get(target).and_then(|t| t.get(name)) {
            let old_v = Version::parse(&old.version);
            match (&new_v, &old_v) {
                (Ok(n), Ok(o)) if n <= o => {
                    eprintln!(
                        "Skipping inclusion of '{name}' '{}' in '{target}', as it has already '{}'.",
                        pkg.version, old.version
                    );
                    return false;
                }
                (Ok(_), Ok(_)) => {}
                _ => {
                    eprintln!("Parse errors processing versions of {name}.");
                    self.fail(code::ERROR);
                    return false;
                }
            }
        }
        let t = self.state.targets.entry(target.to_string()).or_default();
        if let Some(old) = t.insert(name.to_string(), pkg) {
            self.dereferenced.extend(old.files);
        }
        true
    }

    /// Remove `name` from `target`; its files lose a use.
    pub fn remove_from_target(&mut self, target: &str, name: &str) -> Option<Package> {
        let old = self.state.targets.get_mut(target)?.remove(name)?;
        self.dereferenced.extend(old.files.iter().cloned());
        Some(old)
    }

    // ----------------------------------------------------------- includedeb

    /// reprepro's `includedeb` for one file.
    pub fn include_deb(&mut self, d: &Distribution, component: &str, path: &str) {
        if let Err(c) = self.try_include_deb(d, component, path) {
            self.fail(c);
        }
    }

    fn try_include_deb(&mut self, d: &Distribution, component: &str, path: &str) -> Result<(), u8> {
        let p = Path::new(path);
        let mut deb = deb::read(p).map_err(|e| {
            eprintln!("{e}");
            e.exit_code() as u8
        })?;
        if let Some(w) = crate::checks::version_warning(deb.version()) {
            // reprepro prints it twice: when reading and when checking.
            eprintln!("{w}");
            eprintln!("{w}");
        }
        let arch = deb.architecture().to_string();
        let arch = arch.as_str();
        if arch != "all" && !d.architectures.iter().any(|a| a == arch) {
            eprintln!(
                "Error looking at '{path}': '{arch}' is not one of the valid architectures: '{}'",
                d.architectures.join(" ")
            );
            return Err(code::ERROR);
        }
        let filekey = pool::file_key(
            component,
            deb.source(),
            &pool::binary_file_name(deb.package(), deb.version(), arch),
        );
        deb.checksums = self.preinclude(p, path, &filekey)?;
        let entry = packages::entry_for(&deb, &filekey);
        let pkg = Package {
            version: deb.version().to_string(),
            source: deb.source().to_string(),
            source_version: deb.source_version().to_string(),
            entry,
            files: vec![filekey],
        };
        let archs: Vec<&str> = if arch == "all" {
            d.binary_architectures().collect()
        } else {
            vec![arch]
        };
        for a in archs {
            self.add_to_target(
                &target_id(&d.codename, component, a),
                deb.package(),
                pkg.clone(),
            );
        }
        Ok(())
    }

    // ----------------------------------------------------------- includedsc

    /// reprepro's `includedsc` for one file.
    pub fn include_dsc(&mut self, d: &Distribution, component: &str, path: &str) {
        if let Err(c) = self.try_include_dsc(d, component, path) {
            self.fail(c);
        }
    }

    fn try_include_dsc(&mut self, d: &Distribution, component: &str, path: &str) -> Result<(), u8> {
        if !d.has_source() {
            eprintln!(
                "Cannot put a source package into Distribution '{}' not having 'source' in its 'Architectures:'-field!",
                d.codename
            );
            return Err(code::ERROR);
        }
        let p = Path::new(path);
        let mut dsc = dsc::read(p).map_err(|e| {
            eprintln!("{e}");
            code::ERROR
        })?;
        if let Some(w) = crate::checks::version_warning(&dsc.version) {
            eprintln!("{w}");
        }
        let dir = pool::source_dir(component, &dsc.name);
        // The .dsc itself first.
        let dsc_key = format!("{dir}/{}", dsc.dsc_file_name());
        let dsc_sums = self.preinclude(p, path, &dsc_key)?;
        dsc.files[0].checksums = dsc_sums;
        let src_dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        let shown_dir = path.rsplit_once('/').map_or(".", |(d, _)| d).to_string();
        let mut keys = vec![dsc_key];
        for f in dsc.files[1..].iter().cloned() {
            let key = format!("{dir}/{}", f.name);
            self.check_include_file(&src_dir, &shown_dir, &f, &key)?;
            keys.push(key);
        }
        let entry = sources::entry(
            &dsc.chunk,
            &dsc.name,
            &dsc.section,
            &dsc.priority,
            &dir,
            &dsc.files,
        );
        let pkg = Package {
            version: dsc.version.clone(),
            source: dsc.name.clone(),
            source_version: dsc.version.clone(),
            entry,
            files: keys,
        };
        self.add_to_target(&target_id(&d.codename, component, "source"), &dsc.name, pkg);
        Ok(())
    }

    /// reprepro's `files_checkincludefile`: a file a `.dsc` lists. If the
    /// pool knows it, the listed checksums must match the pool's (the staged
    /// file is not read); otherwise it is copied in and must match the list.
    fn check_include_file(
        &mut self,
        src_dir: &Path,
        shown_dir: &str,
        f: &dsc::DscFile,
        key: &str,
    ) -> Result<(), u8> {
        if let Some(known) = self.state.files.get(key).cloned() {
            if known != f.checksums {
                eprintln!(
                    "ERROR: '{shown_dir}/{}' cannot be included as '{key}'.\n\
                     Already existing files can only be included again, if they are the same, but:",
                    f.name
                );
                print_differences(&known, &f.checksums);
                return Err(code::WRONG_MD5);
            }
            return Ok(());
        }
        let src = src_dir.join(&f.name);
        if !src.exists() {
            eprintln!("Could not open '{shown_dir}/{}'!", f.name);
            return Err(code::MISSING);
        }
        let got = self.copy_in(&src, key)?;
        if got != f.checksums {
            self.delete_pool_file(key);
            self.added.remove(key);
            eprintln!(
                "ERROR: Unexpected content of file '{shown_dir}/{}'!",
                f.name
            );
            print_differences(&f.checksums, &got);
            return Err(code::WRONG_MD5);
        }
        Ok(())
    }

    // ------------------------------------------------------------ finishing

    /// The end of every command: tidy the pool as reprepro does, save the
    /// state, and return the exit status.
    pub fn finish(mut self, save: bool) -> u8 {
        // Files copied in but used by nothing.
        let unused: Vec<String> = self
            .added
            .iter()
            .filter(|f| !self.state.is_used(f))
            .cloned()
            .collect();
        if !unused.is_empty() {
            println!(
                "Deleting files just added to the pool but not used.\n(to avoid use --keepunusednewfiles next time)"
            );
            for f in &unused {
                self.delete_pool_file(f);
            }
        }
        // Files that lost their last use, unless something failed.
        let lost: Vec<String> = self
            .dereferenced
            .iter()
            .filter(|f| {
                !unused.contains(f) && self.state.files.contains_key(*f) && !self.state.is_used(f)
            })
            .cloned()
            .collect();
        if self.failed() {
            if !self.dereferenced.is_empty() {
                eprintln!(
                    "Not deleting possibly left over files due to previous errors.\n\
                     (To keep the files in the still existing index files from vanishing)\n\
                     Use dumpunreferenced/deleteunreferenced to show/delete files without references."
                );
            }
        } else if !lost.is_empty() {
            println!("Deleting files no longer referenced...");
            for f in &lost {
                self.delete_pool_file(f);
            }
        }
        if save && let Err(e) = self.state.save(&self.layout.dbdir) {
            eprintln!("{e}");
            self.fail(code::ERROR);
        }
        match self.error {
            Some(c) => {
                eprintln!("There have been errors!");
                c
            }
            None => 0,
        }
    }
}

/// reprepro's `checksums_printdifferences`.
fn print_differences(expected: &Checksums, got: &Checksums) {
    for (name, a, b) in [
        ("md5", expected.md5.as_str(), got.md5.as_str()),
        ("sha1", expected.sha1.as_str(), got.sha1.as_str()),
        ("sha256", expected.sha256.as_str(), got.sha256.as_str()),
    ] {
        if a != b {
            eprintln!("{name} expected: {a}, got: {b}");
        }
    }
    if expected.size != got.size {
        eprintln!("size expected: {}, got: {}", expected.size, got.size);
    }
}
