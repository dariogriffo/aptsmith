//! reprepro's standard layout and the parts of `conf/` the mirror uses.
//!
//! Only the fields and values the mirror's configuration holds are accepted.
//! Anything else is an error naming it: aptsmith never guesses what an
//! unfamiliar setting means.

use std::fmt;
use std::path::{Path, PathBuf};

// --------------------------------------------------------------------- layout

/// Where everything lives, as reprepro decides it:
///
/// - base directory: `-b`/`--basedir`, otherwise the current directory;
/// - `conf/`: `--confdir`, otherwise `<base>/conf`;
/// - `db/`: `--dbdir`, otherwise `<base>/db`;
/// - `dists/` and `pool/`: under the base directory.
///
/// A relative path is taken from the current directory. reprepro's `+b/`,
/// `+o/` and `+c/` prefixes are not used by the mirror and are refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub basedir: PathBuf,
    pub confdir: PathBuf,
    pub dbdir: PathBuf,
}

impl Layout {
    pub fn new(
        cwd: &Path,
        basedir: Option<&str>,
        confdir: Option<&str>,
        dbdir: Option<&str>,
    ) -> Result<Layout, ConfError> {
        let resolve = |flag: &str, p: &str| -> Result<PathBuf, ConfError> {
            if p.starts_with('+') {
                return Err(ConfError::general(format!(
                    "{flag} {p}: the +b/, +o/ and +c/ prefixes are not supported"
                )));
            }
            if p.is_empty() {
                return Err(ConfError::general(format!("{flag}: empty path")));
            }
            Ok(cwd.join(p))
        };
        let basedir = match basedir {
            Some(b) => resolve("--basedir", b)?,
            None => cwd.to_path_buf(),
        };
        let confdir = match confdir {
            Some(c) => resolve("--confdir", c)?,
            None => basedir.join("conf"),
        };
        let dbdir = match dbdir {
            Some(d) => resolve("--dbdir", d)?,
            None => basedir.join("db"),
        };
        Ok(Layout {
            basedir,
            confdir,
            dbdir,
        })
    }

    pub fn distdir(&self) -> PathBuf {
        self.basedir.join("dists")
    }

    pub fn pooldir(&self) -> PathBuf {
        self.basedir.join("pool")
    }
}

// --------------------------------------------------------------------- errors

/// A configuration error: which file and line, and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfError {
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub message: String,
}

impl ConfError {
    fn general(message: String) -> ConfError {
        ConfError {
            file: None,
            line: None,
            message,
        }
    }

    fn at(line: usize, message: String) -> ConfError {
        ConfError {
            file: None,
            line: Some(line),
            message,
        }
    }

    fn in_file(mut self, file: &Path) -> ConfError {
        self.file = Some(file.to_path_buf());
        self
    }
}

impl fmt::Display for ConfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.file, self.line) {
            (Some(p), Some(l)) => write!(f, "{}:{l}: {}", p.display(), self.message),
            (Some(p), None) => write!(f, "{}: {}", p.display(), self.message),
            (None, Some(l)) => write!(f, "line {l}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ConfError {}

// ------------------------------------------------------------- stanza reader

/// One stanza: fields in file order, with the line each field starts on.
#[derive(Clone, Debug, Default)]
struct Stanza {
    line: usize,
    fields: Vec<(String, String, usize)>,
}

/// Split a reprepro config file into stanzas.
///
/// Blank lines separate stanzas, `#` starts a comment line, and a line
/// starting with a space or tab continues the previous field.
fn stanzas(text: &str) -> Result<Vec<Stanza>, ConfError> {
    let mut out = Vec::new();
    let mut cur: Option<Stanza> = None;
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        if raw.starts_with('#') {
            continue;
        }
        if raw.trim().is_empty() {
            if let Some(s) = cur.take() {
                out.push(s);
            }
            continue;
        }
        if raw.starts_with(' ') || raw.starts_with('\t') {
            let s = cur.as_mut().ok_or_else(|| {
                ConfError::at(n, "continuation line without a field before it".into())
            })?;
            let last = s.fields.last_mut().ok_or_else(|| {
                ConfError::at(n, "continuation line without a field before it".into())
            })?;
            if !last.1.is_empty() {
                last.1.push(' ');
            }
            last.1.push_str(raw.trim());
            continue;
        }
        let (name, value) = raw
            .split_once(':')
            .ok_or_else(|| ConfError::at(n, format!("expected 'Field: value', got {raw:?}")))?;
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(ConfError::at(n, format!("bad field name {name:?}")));
        }
        let s = cur.get_or_insert_with(|| Stanza {
            line: n,
            fields: Vec::new(),
        });
        if s.fields
            .iter()
            .any(|(f, _, _)| f.eq_ignore_ascii_case(name))
        {
            return Err(ConfError::at(n, format!("field {name} given twice")));
        }
        s.fields
            .push((name.to_string(), value.trim().to_string(), n));
    }
    if let Some(s) = cur.take() {
        out.push(s);
    }
    Ok(out)
}

impl Stanza {
    /// Check every field is one of `allowed` (case as reprepro: any case).
    fn only(&self, allowed: &[&str]) -> Result<(), ConfError> {
        for (f, _, l) in &self.fields {
            if !allowed.iter().any(|a| a.eq_ignore_ascii_case(f)) {
                return Err(ConfError::at(*l, format!("unsupported field {f}")));
            }
        }
        Ok(())
    }

    fn get(&self, name: &str) -> Option<(&str, usize)> {
        self.fields
            .iter()
            .find(|(f, _, _)| f.eq_ignore_ascii_case(name))
            .map(|(_, v, l)| (v.as_str(), *l))
    }

    fn require(&self, name: &str) -> Result<(&str, usize), ConfError> {
        match self.get(name) {
            Some(("", _)) => Err(ConfError::at(self.line, format!("field {name} is empty"))),
            Some(x) => Ok(x),
            None => Err(ConfError::at(self.line, format!("missing field {name}"))),
        }
    }
}

fn words(v: &str) -> Vec<String> {
    v.split_whitespace().map(str::to_string).collect()
}

// -------------------------------------------------------- conf/distributions

/// One `conf/distributions` stanza.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Distribution {
    pub codename: String,
    /// `Suite:`; the mirror always sets it to the codename.
    pub suite: Option<String>,
    /// As written, `source` included, in file order.
    pub architectures: Vec<String>,
    pub components: Vec<String>,
    /// `None` when the stanza has no Description (the field is then left
    /// out of Release files).
    pub description: Option<String>,
    /// Key to sign with. `None` means unsigned.
    pub sign_with: Option<String>,
    /// Names of `conf/pulls` rules this suite is filled from.
    pub pull: Vec<String>,
    /// Whether the uncompressed `Sources` is written next to `Sources.gz`
    /// (`DscIndices: Sources Release . .gz`). reprepro's default, like the
    /// mirror's `Sources Release .gz`, writes only `Sources.gz`.
    pub plain_sources: bool,
}

impl Distribution {
    /// Binary architectures, in file order, without `source`.
    pub fn binary_architectures(&self) -> impl Iterator<Item = &str> {
        self.architectures
            .iter()
            .map(String::as_str)
            .filter(|a| *a != "source")
    }

    pub fn has_source(&self) -> bool {
        self.architectures.iter().any(|a| a == "source")
    }
}

const DIST_FIELDS: &[&str] = &[
    "Codename",
    "Suite",
    "Architectures",
    "Components",
    "Description",
    "SignWith",
    "Tracking",
    "DscIndices",
    "Pull",
];

/// Parse the text of `conf/distributions`.
pub fn parse_distributions(text: &str) -> Result<Vec<Distribution>, ConfError> {
    let mut out: Vec<Distribution> = Vec::new();
    for s in stanzas(text)? {
        s.only(DIST_FIELDS)?;
        let (codename, l) = s.require("Codename")?;
        if codename.contains(char::is_whitespace) || codename.contains('/') {
            return Err(ConfError::at(l, format!("bad Codename {codename:?}")));
        }
        if out.iter().any(|d| d.codename == codename) {
            return Err(ConfError::at(l, format!("Codename {codename} given twice")));
        }
        let architectures = words(s.require("Architectures")?.0);
        if !architectures.iter().any(|a| a != "source") {
            return Err(ConfError::at(s.line, "no binary architecture".into()));
        }
        let components = words(s.require("Components")?.0);
        // Tracking: only `minimal`, or none (reprepro's default). Neither
        // changes what is published by the commands aptsmith supports.
        if let Some((v, l)) = s.get("Tracking")
            && v != "minimal"
        {
            return Err(ConfError::at(
                l,
                format!("unsupported Tracking value {v:?} (only 'minimal' is supported)"),
            ));
        }
        // DscIndices: none (reprepro's default, `Sources.gz` only), the
        // mirror's value, or with the uncompressed `Sources` too.
        let plain_sources = match s.get("DscIndices") {
            None => false,
            Some(("Sources Release . .gz", _)) => true,
            Some(("Sources Release .gz", _)) => false,
            Some((v, l)) => {
                return Err(ConfError::at(
                    l,
                    format!(
                        "unsupported DscIndices value {v:?} (only 'Sources Release .gz' \
                         and 'Sources Release . .gz' are supported)"
                    ),
                ));
            }
        };
        out.push(Distribution {
            codename: codename.to_string(),
            suite: s.get("Suite").map(|(v, _)| v.to_string()),
            architectures,
            components,
            description: s.get("Description").map(|(v, _)| v.to_string()),
            sign_with: s.get("SignWith").map(|(v, _)| v.to_string()),
            pull: s.get("Pull").map(|(v, _)| words(v)).unwrap_or_default(),
            plain_sources,
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------ conf/pulls

/// One `conf/pulls` rule: fill a suite from another suite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullRule {
    pub name: String,
    pub from: String,
}

/// Parse the text of `conf/pulls`.
pub fn parse_pulls(text: &str) -> Result<Vec<PullRule>, ConfError> {
    let mut out: Vec<PullRule> = Vec::new();
    for s in stanzas(text)? {
        s.only(&["Name", "From"])?;
        let (name, l) = s.require("Name")?;
        if out.iter().any(|r| r.name == name) {
            return Err(ConfError::at(l, format!("pull rule {name} given twice")));
        }
        out.push(PullRule {
            name: name.to_string(),
            from: s.require("From")?.0.to_string(),
        });
    }
    Ok(out)
}

// --------------------------------------------------------------------- config

/// The whole configuration, checked for consistency.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub distributions: Vec<Distribution>,
    pub pulls: Vec<PullRule>,
}

impl Config {
    /// Read `<confdir>/distributions` and, if present, `<confdir>/pulls`.
    pub fn load(confdir: &Path) -> Result<Config, ConfError> {
        let dpath = confdir.join("distributions");
        let text = std::fs::read_to_string(&dpath)
            .map_err(|e| ConfError::general(format!("cannot read: {e}")).in_file(&dpath))?;
        let distributions = parse_distributions(&text).map_err(|e| e.in_file(&dpath))?;
        let ppath = confdir.join("pulls");
        let pulls = match std::fs::read_to_string(&ppath) {
            Ok(t) => parse_pulls(&t).map_err(|e| e.in_file(&ppath))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                return Err(ConfError::general(format!("cannot read: {e}")).in_file(&ppath));
            }
        };
        Config::new(distributions, pulls).map_err(|e| e.in_file(confdir))
    }

    /// Check that pull rules and the suites they name exist.
    pub fn new(
        distributions: Vec<Distribution>,
        pulls: Vec<PullRule>,
    ) -> Result<Config, ConfError> {
        for d in &distributions {
            for p in &d.pull {
                let rule = pulls.iter().find(|r| &r.name == p).ok_or_else(|| {
                    ConfError::general(format!("{}: Pull names unknown rule {p}", d.codename))
                })?;
                if !distributions.iter().any(|x| x.codename == rule.from) {
                    return Err(ConfError::general(format!(
                        "pull rule {} takes from unknown suite {}",
                        rule.name, rule.from
                    )));
                }
            }
        }
        Ok(Config {
            distributions,
            pulls,
        })
    }

    pub fn distribution(&self, codename: &str) -> Option<&Distribution> {
        self.distributions.iter().find(|d| d.codename == codename)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "Codename: trixie\nArchitectures: source amd64 arm64\nComponents: main\n\
        Description: Test repo\nSignWith: ABCD\nSuite: trixie\nTracking: minimal\n\
        DscIndices: Sources Release .gz\n";

    #[test]
    fn reads_every_field() {
        let d = parse_distributions(ONE).unwrap();
        assert_eq!(d.len(), 1);
        let d = &d[0];
        assert_eq!(d.codename, "trixie");
        assert_eq!(d.suite.as_deref(), Some("trixie"));
        assert_eq!(d.architectures, ["source", "amd64", "arm64"]);
        assert_eq!(
            d.binary_architectures().collect::<Vec<_>>(),
            ["amd64", "arm64"]
        );
        assert!(d.has_source());
        assert_eq!(d.components, ["main"]);
        assert_eq!(d.description.as_deref(), Some("Test repo"));
        assert_eq!(d.sign_with.as_deref(), Some("ABCD"));
        assert!(d.pull.is_empty());
    }

    #[test]
    fn comments_blank_lines_and_continuations() {
        let text = format!(
            "# a comment\n\n{ONE}\n# between\n\n{}Pull: a\n  b\n",
            ONE.replace("trixie", "sid")
        );
        let d = parse_distributions(&text).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].pull, ["a", "b"]);
    }

    #[test]
    fn field_names_ignore_case() {
        let d = parse_distributions(&ONE.replace("Codename:", "codename:")).unwrap();
        assert_eq!(d[0].codename, "trixie");
    }

    #[test]
    fn unknown_field_is_an_error_naming_it() {
        let e = parse_distributions(&format!("{ONE}Origin: me\n")).unwrap_err();
        assert_eq!(e.line, Some(9));
        assert!(e.message.contains("unsupported field Origin"), "{e}");
    }

    #[test]
    fn unsupported_values_are_errors() {
        let e = parse_distributions(&ONE.replace("minimal", "all")).unwrap_err();
        assert!(e.message.contains("Tracking"), "{e}");
        let e = parse_distributions(&ONE.replace("Sources Release .gz", "Sources Release .xz"))
            .unwrap_err();
        assert!(e.message.contains("DscIndices"), "{e}");
    }

    #[test]
    fn reprepro_defaults() {
        let d = parse_distributions(ONE).unwrap();
        assert!(!d[0].plain_sources);
        let plain = ONE
            .replace("Tracking: minimal\n", "")
            .replace("DscIndices: Sources Release .gz\n", "");
        let d = parse_distributions(&plain).unwrap();
        assert!(!d[0].plain_sources);
        let d = parse_distributions(&ONE.replace("Sources Release .gz", "Sources Release . .gz"))
            .unwrap();
        assert!(d[0].plain_sources);
    }

    #[test]
    fn missing_and_repeated() {
        let e = parse_distributions(&ONE.replace("Codename: trixie\n", "")).unwrap_err();
        assert!(e.message.contains("missing field Codename"), "{e}");
        let e = parse_distributions(&format!("{ONE}Suite: x\n")).unwrap_err();
        assert!(e.message.contains("given twice"), "{e}");
        let e = parse_distributions(&format!("{ONE}\n{ONE}")).unwrap_err();
        assert!(e.message.contains("Codename trixie given twice"), "{e}");
        let e = parse_distributions("  orphan\n").unwrap_err();
        assert!(e.message.contains("continuation"), "{e}");
        let e = parse_distributions("no colon here\n").unwrap_err();
        assert!(e.message.contains("Field: value"), "{e}");
    }

    #[test]
    fn pulls_and_their_checks() {
        let p = parse_pulls("# c\nName: from-sid\nFrom: sid\n\nName: x\nFrom: trixie\n").unwrap();
        assert_eq!(
            p,
            [
                PullRule {
                    name: "from-sid".into(),
                    from: "sid".into()
                },
                PullRule {
                    name: "x".into(),
                    from: "trixie".into()
                },
            ]
        );
        let e = parse_pulls("Name: a\nFrom: b\nArchitectures: amd64\n").unwrap_err();
        assert!(e.message.contains("unsupported field Architectures"), "{e}");

        let mut dists = parse_distributions(ONE).unwrap();
        dists[0].pull = vec!["nope".into()];
        let e = Config::new(dists.clone(), vec![]).unwrap_err();
        assert!(e.message.contains("unknown rule nope"), "{e}");
        let e = Config::new(
            dists,
            vec![PullRule {
                name: "nope".into(),
                from: "bookworm".into(),
            }],
        )
        .unwrap_err();
        assert!(e.message.contains("unknown suite bookworm"), "{e}");
    }

    #[test]
    fn layout_defaults_and_overrides() {
        let cwd = Path::new("/work/apt");
        let l = Layout::new(cwd, None, None, None).unwrap();
        assert_eq!(l.basedir, Path::new("/work/apt"));
        assert_eq!(l.confdir, Path::new("/work/apt/conf"));
        assert_eq!(l.dbdir, Path::new("/work/apt/db"));
        assert_eq!(l.distdir(), Path::new("/work/apt/dists"));
        assert_eq!(l.pooldir(), Path::new("/work/apt/pool"));

        // The mirror: run from apt/ with both dirs given.
        let l = Layout::new(cwd, None, Some("/m/reprepro/conf"), Some("/m/reprepro/db")).unwrap();
        assert_eq!(l.basedir, Path::new("/work/apt"));
        assert_eq!(l.confdir, Path::new("/m/reprepro/conf"));
        assert_eq!(l.dbdir, Path::new("/m/reprepro/db"));
        assert_eq!(l.distdir(), Path::new("/work/apt/dists"));

        // -b moves everything not given explicitly.
        let l = Layout::new(cwd, Some("../repo"), None, Some("db2")).unwrap();
        assert_eq!(l.basedir, Path::new("/work/apt/../repo"));
        assert_eq!(l.confdir, Path::new("/work/apt/../repo/conf"));
        assert_eq!(l.dbdir, Path::new("/work/apt/db2"));
        assert_eq!(l.pooldir(), Path::new("/work/apt/../repo/pool"));

        let e = Layout::new(cwd, None, Some("+b/conf"), None).unwrap_err();
        assert!(e.message.contains("+b/"), "{e}");
    }
}
