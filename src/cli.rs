//! The command line: reprepro's, limited to what the mirror runs.
//!
//! ```text
//! aptsmith [-b <basedir>] [--confdir <dir>] [--dbdir <dir>] [--export=never]
//!          [-C <component>] [-T dsc] [--list-format <format>] <command> <args…>
//! ```
//!
//! Options come before the command, as the mirror writes them. Any option,
//! value or command outside that list is an error naming it.

use crate::conf::{Config, Layout};
use crate::db::{Lock, State};
use crate::repo::{Session, code};

/// Parsed global options.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub basedir: Option<String>,
    pub confdir: Option<String>,
    pub dbdir: Option<String>,
    /// `--export=never`; without it, suites that changed are exported.
    pub export_never: bool,
    pub component: Option<String>,
    pub package_type: Option<String>,
    pub list_format: Option<String>,
}

/// Split `args` (without the program name) into options, command and its
/// arguments.
pub fn parse(args: &[String]) -> Result<(Options, String, Vec<String>), String> {
    let mut o = Options::default();
    let mut i = 0;
    let value = |i: &mut usize, flag: &str, inline: Option<&str>| -> Result<String, String> {
        if let Some(v) = inline {
            return Ok(v.to_string());
        }
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("option {flag} needs a value"))
    };
    while i < args.len() {
        let a = args[i].as_str();
        if !a.starts_with('-') {
            break;
        }
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (a, None),
        };
        match flag {
            "-b" | "--basedir" => o.basedir = Some(value(&mut i, flag, inline)?),
            "--confdir" => o.confdir = Some(value(&mut i, flag, inline)?),
            "--dbdir" => o.dbdir = Some(value(&mut i, flag, inline)?),
            "--export" => {
                let v = value(&mut i, flag, inline)?;
                o.export_never = match v.as_str() {
                    "never" => true,
                    "changed" => false,
                    _ => {
                        return Err(format!(
                            "--export={v}: aptsmith supports --export=never and --export=changed"
                        ));
                    }
                };
            }
            "-C" | "--component" => o.component = Some(value(&mut i, flag, inline)?),
            "-T" | "--type" => {
                let v = value(&mut i, flag, inline)?;
                if v != "dsc" {
                    return Err(format!("-T {v}: aptsmith only supports -T dsc"));
                }
                o.package_type = Some(v);
            }
            "--list-format" => o.list_format = Some(value(&mut i, flag, inline)?),
            _ => return Err(format!("unsupported option {a}")),
        }
        i += 1;
    }
    let command = args.get(i).cloned().ok_or("no command given")?;
    Ok((o, command, args[i + 1..].to_vec()))
}

/// Run a command line; returns the exit status.
pub fn run(args: &[String]) -> i32 {
    if args.len() == 1 && args[0] == "--version" {
        crate::outln!("aptsmith {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    if args.first().is_some_and(|a| a == "compare") {
        return compare(&args[1..]);
    }
    let (opts, command, rest) = match parse(args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("aptsmith: {e}");
            return code::ERROR as i32;
        }
    };
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("aptsmith: cannot read the current directory: {e}");
            return code::ERROR as i32;
        }
    };
    let layout = match Layout::new(
        &cwd,
        opts.basedir.as_deref(),
        opts.confdir.as_deref(),
        opts.dbdir.as_deref(),
    ) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return code::ERROR as i32;
        }
    };
    let config = match Config::load(&layout.confdir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return code::ERROR as i32;
        }
    };
    match command.as_str() {
        "includedeb" | "includedsc" | "export" | "removematched" | "pull" | "removesrc" => {}
        "list" | "listfilter" => return list(&layout, &config, &opts, &command, &rest),
        "import" => return import(&layout, &config, &rest),
        other => {
            eprintln!("aptsmith: unsupported command '{other}'");
            return code::ERROR as i32;
        }
    }
    let changes = command != "export";
    let _lock = match Lock::take(&layout.dbdir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return code::ERROR as i32;
        }
    };
    let state = match State::load(&layout.dbdir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return code::ERROR as i32;
        }
    };
    let mut s = Session::new(&layout, &config, state);
    s.export_changed = changes && !opts.export_never;
    match command.as_str() {
        "includedeb" => include(&mut s, &opts, &rest, "includedeb", ".deb"),
        "includedsc" => include(&mut s, &opts, &rest, "includedsc", ".dsc"),
        "removesrc" => {
            if !(2..=3).contains(&rest.len()) {
                eprintln!("aptsmith: removesrc <codename> <source> [<version>]");
                s.fail(code::ERROR);
            } else if let Some(d) = s.distribution(&rest[0]) {
                s.remove_source(d, &rest[1], rest.get(2).map(String::as_str));
            }
        }
        "removematched" => {
            if rest.len() != 2 {
                eprintln!("aptsmith: removematched <codename> <glob>");
                s.fail(code::ERROR);
            } else if let Some(d) = s.distribution(&rest[0]) {
                s.remove_matched(d, opts.component.as_deref(), &rest[1]);
            }
        }
        "pull" => {
            let names: Vec<String> = if rest.is_empty() {
                config
                    .distributions
                    .iter()
                    .filter(|d| !d.pull.is_empty())
                    .map(|d| d.codename.clone())
                    .collect()
            } else {
                rest.clone()
            };
            for n in names {
                if let Some(d) = s.distribution(&n) {
                    s.pull(d, opts.component.as_deref());
                }
            }
        }
        "export" => export(&mut s, &rest),
        _ => unreachable!(),
    }
    s.finish(changes) as i32
}

/// `compare [--dists-only] --keyring <file> <left> <right>`: aptsmith's own
/// command (not reprepro's) to compare two published trees: `.gz` files by
/// content, top Release files without `Date:`, signatures verified with
/// gpgv and sqv. Exit status 0 when equal, 1 when not.
fn compare(args: &[String]) -> i32 {
    let mut keyring = None;
    let mut dists_only = false;
    let mut dirs = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--keyring" => {
                i += 1;
                keyring = args.get(i).cloned();
            }
            "--dists-only" => dists_only = true,
            a if a.starts_with('-') => {
                eprintln!("aptsmith compare: unsupported option {a}");
                return 2;
            }
            a => dirs.push(a.to_string()),
        }
        i += 1;
    }
    let (Some(keyring), [left, right]) = (keyring, dirs.as_slice()) else {
        eprintln!("aptsmith compare [--dists-only] --keyring <file> <left> <right>");
        return 2;
    };
    let opts = crate::compare::Options {
        keyring: keyring.into(),
    };
    let tops: &[&str] = if dists_only {
        &["dists"]
    } else {
        &["dists", "pool"]
    };
    let report = crate::compare::compare_parts(left.as_ref(), right.as_ref(), &opts, tops);
    if report.is_empty() {
        crate::outln!("no differences");
        0
    } else {
        crate::outln!("{report}");
        1
    }
}

/// `list <suite> [<name>]` and `listfilter <suite> <formula>`: read only.
fn list(layout: &Layout, config: &Config, opts: &Options, command: &str, rest: &[String]) -> i32 {
    let usage = || {
        eprintln!("aptsmith: list <codename> [<package>] | listfilter <codename> <formula>");
        code::ERROR as i32
    };
    let format = match opts.list_format.as_deref().map(crate::list::Format::parse) {
        None => crate::list::Format::default_format(),
        Some(Ok(f)) => f,
        Some(Err(e)) => {
            eprintln!("aptsmith: {e}");
            return code::ERROR as i32;
        }
    };
    let filter;
    let select = match (command, rest) {
        ("list", [_]) => crate::list::Select::Name(None),
        ("list", [_, n]) => crate::list::Select::Name(Some(n.as_str())),
        ("listfilter", [_, f]) => match crate::list::Filter::parse(f) {
            Ok(f) => {
                filter = f;
                crate::list::Select::Filter(&filter)
            }
            Err(e) => {
                eprintln!("aptsmith: {e}");
                return code::ERROR as i32;
            }
        },
        _ => return usage(),
    };
    let Some(d) = config.distribution(&rest[0]) else {
        eprintln!("Cannot find definition of distribution '{}'!", rest[0]);
        eprintln!("There have been errors!");
        return code::MISSING as i32;
    };
    let state = match State::load(&layout.dbdir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return code::ERROR as i32;
        }
    };
    let only_source = opts.package_type.is_some();
    crate::out!(
        "{}",
        crate::list::list(
            &state,
            d,
            opts.component.as_deref(),
            only_source,
            &select,
            &format
        )
    );
    0
}

/// `import [--dry-run]`: fill db/ from the tree reprepro published.
fn import(layout: &Layout, config: &Config, rest: &[String]) -> i32 {
    let dry = match rest {
        [] => false,
        [a] if a == "--dry-run" => true,
        _ => {
            eprintln!("aptsmith: import [--dry-run]");
            return code::ERROR as i32;
        }
    };
    let _lock = match Lock::take(&layout.dbdir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            return code::ERROR as i32;
        }
    };
    let state_file = layout.dbdir.join(crate::db::STATE_FILE);
    if !dry && state_file.exists() {
        eprintln!(
            "aptsmith: {} already exists; import only starts a new state",
            state_file.display()
        );
        return code::ERROR as i32;
    }
    let r = crate::import::import(layout, config);
    for p in &r.problems {
        eprintln!("problem: {p}");
    }
    crate::outln!(
        "{} packages, {} pool files ({} named by no index), {} problems",
        r.packages,
        r.state.files.len(),
        r.unreferenced.len(),
        r.problems.len()
    );
    for u in &r.unreferenced {
        crate::outln!("unreferenced: {u}");
    }
    if !r.problems.is_empty() {
        eprintln!("Nothing imported.");
        return code::ERROR as i32;
    }
    if dry {
        return 0;
    }
    match r.state.save(&layout.dbdir) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            code::ERROR as i32
        }
    }
}

fn include(s: &mut Session, opts: &Options, rest: &[String], name: &str, ext: &str) {
    if rest.len() < 2 || (name == "includedsc" && rest.len() != 2) {
        eprintln!(
            "aptsmith: {name} <codename> <file>{}",
            if name == "includedeb" { "…" } else { "" }
        );
        s.fail(code::ERROR);
        return;
    }
    for f in &rest[1..] {
        if !f.ends_with(ext) {
            // reprepro names the file for includedeb only.
            if name == "includedeb" {
                eprintln!(
                    "{name} called with file '{f}' not ending with '{ext}'\nTo ignore use --ignore=extension."
                );
            } else {
                eprintln!(
                    "{name} called with a file not ending with '{ext}'\nTo ignore use --ignore=extension."
                );
            }
            s.fail(code::ERROR);
            return;
        }
    }
    let Some(d) = s.distribution(&rest[0]) else {
        return;
    };
    // Without -C, the only component; with several, aptsmith does not
    // guess (reprepro would, from the Section field).
    let component = match (opts.component.as_deref(), d.components.as_slice()) {
        (Some(c), _) => c,
        (None, [only]) => only.as_str(),
        (None, _) => {
            eprintln!(
                "aptsmith: {name} needs -C <component>: '{}' has several components",
                d.codename
            );
            s.fail(code::ERROR);
            return;
        }
    };
    if !d.components.iter().any(|c| c == component) {
        eprintln!(
            "'{component}' is not part of the components of '{}'",
            d.codename
        );
        s.fail(code::ERROR);
        return;
    }
    for f in &rest[1..] {
        if name == "includedeb" {
            s.include_deb(d, component, f);
        } else {
            s.include_dsc(d, component, f);
        }
    }
}

fn export(s: &mut Session, rest: &[String]) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let names: Vec<String> = if rest.is_empty() {
        s.config
            .distributions
            .iter()
            .map(|d| d.codename.clone())
            .collect()
    } else {
        rest.to_vec()
    };
    for n in names {
        let Some(d) = s.distribution(&n) else {
            continue;
        };
        if let Err(e) = crate::export::export(s.layout, d, &s.state, now) {
            eprintln!("{e}");
            s.fail(code::ERROR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_the_mirror_invocations() {
        let (o, c, r) = parse(&v(&[
            "--dbdir",
            "/m/db",
            "--confdir",
            "/m/conf",
            "--export=never",
            "-C",
            "main",
            "includedeb",
            "trixie",
            "a.deb",
        ]))
        .unwrap();
        assert_eq!(o.dbdir.as_deref(), Some("/m/db"));
        assert_eq!(o.confdir.as_deref(), Some("/m/conf"));
        assert!(o.export_never);
        assert_eq!(o.component.as_deref(), Some("main"));
        assert_eq!((c.as_str(), r), ("includedeb", v(&["trixie", "a.deb"])));
        let (o, c, _) = parse(&v(&[
            "--dbdir=/x",
            "-T",
            "dsc",
            "--list-format",
            "${package}\\n",
            "list",
            "sid",
        ]))
        .unwrap();
        assert_eq!(o.dbdir.as_deref(), Some("/x"));
        assert_eq!(o.list_format.as_deref(), Some("${package}\\n"));
        assert_eq!(c, "list");
    }

    #[test]
    fn export_modes() {
        assert!(
            parse(&v(&["--export=never", "export"]))
                .unwrap()
                .0
                .export_never
        );
        assert!(
            !parse(&v(&["--export=changed", "export"]))
                .unwrap()
                .0
                .export_never
        );
        assert!(!parse(&v(&["export"])).unwrap().0.export_never);
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        assert!(
            parse(&v(&["--export=force", "export"]))
                .unwrap_err()
                .contains("--export=never")
        );
        assert!(
            parse(&v(&["-V", "export"]))
                .unwrap_err()
                .contains("unsupported option -V")
        );
        assert!(
            parse(&v(&["-T", "deb", "list"]))
                .unwrap_err()
                .contains("-T deb")
        );
        assert!(
            parse(&v(&["--dbdir"]))
                .unwrap_err()
                .contains("needs a value")
        );
        assert!(parse(&v(&[])).unwrap_err().contains("no command"));
    }
}
