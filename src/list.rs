//! `list` and `listfilter`, with the `--list-format` variables and the
//! filter forms the mirror uses. Anything else is refused by name.

use crate::conf::Distribution;
use crate::db::{Package, State, target_id};
use crate::repo::{Session, glob_match};

/// One piece of a parsed `--list-format`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Text(String),
    Package,
    Version,
    Source,
    SourceVersion,
    Architecture,
    Component,
    Codename,
}

/// A parsed `--list-format`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format(Vec<Piece>);

impl Format {
    /// reprepro's default list format.
    pub fn default_format() -> Format {
        Format::parse("${$identifier}: ${package} ${version}\\n").expect("valid")
    }

    pub fn parse(f: &str) -> Result<Format, String> {
        let mut out = Vec::new();
        let mut text = String::new();
        let mut it = f.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '\\' => match it.next() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some('r') => text.push('\r'),
                    Some('\\') => text.push('\\'),
                    Some('$') => text.push('$'),
                    Some(o) => return Err(format!("unsupported escape '\\{o}' in --list-format")),
                    None => text.push('\\'),
                },
                '$' if it.peek() == Some(&'{') => {
                    it.next();
                    let mut name = String::new();
                    loop {
                        match it.next() {
                            Some('}') => break,
                            Some(x) => name.push(x),
                            None => {
                                return Err(format!("unterminated '${{{name}' in --list-format"));
                            }
                        }
                    }
                    let piece = match name.as_str() {
                        "package" | "Package" => Piece::Package,
                        "version" | "Version" | "$version" => Piece::Version,
                        "$source" | "source" => Piece::Source,
                        "$sourceversion" => Piece::SourceVersion,
                        "$architecture" => Piece::Architecture,
                        "$component" => Piece::Component,
                        "$codename" => Piece::Codename,
                        "$identifier" => {
                            // codename|component|architecture
                            if !text.is_empty() {
                                out.push(Piece::Text(std::mem::take(&mut text)));
                            }
                            out.push(Piece::Codename);
                            out.push(Piece::Text("|".into()));
                            out.push(Piece::Component);
                            out.push(Piece::Text("|".into()));
                            out.push(Piece::Architecture);
                            continue;
                        }
                        other => {
                            return Err(format!(
                                "unsupported --list-format variable '${{{other}}}'"
                            ));
                        }
                    };
                    if !text.is_empty() {
                        out.push(Piece::Text(std::mem::take(&mut text)));
                    }
                    out.push(piece);
                }
                c => text.push(c),
            }
        }
        if !text.is_empty() {
            out.push(Piece::Text(text));
        }
        Ok(Format(out))
    }

    fn write(
        &self,
        out: &mut String,
        d: &Distribution,
        comp: &str,
        arch: &str,
        name: &str,
        p: &Package,
    ) {
        for piece in &self.0 {
            match piece {
                Piece::Text(t) => out.push_str(t),
                Piece::Package => out.push_str(name),
                Piece::Version => out.push_str(&p.version),
                Piece::Source => out.push_str(&p.source),
                Piece::SourceVersion => out.push_str(&p.source_version),
                Piece::Architecture => out.push_str(arch),
                Piece::Component => out.push_str(comp),
                Piece::Codename => out.push_str(&d.codename),
            }
        }
    }
}

/// A parsed filter formula: only `$Source (% <pattern>)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    source_glob: String,
}

impl Filter {
    pub fn parse(f: &str) -> Result<Filter, String> {
        let refuse = || {
            format!(
                "unsupported filter formula '{f}' (aptsmith supports only '$Source (% <pattern>)')"
            )
        };
        let rest = f
            .trim()
            .strip_prefix("$Source")
            .ok_or_else(refuse)?
            .trim_start();
        let inner = rest
            .strip_prefix('(')
            .and_then(|r| r.strip_suffix(')'))
            .ok_or_else(refuse)?;
        let glob = inner
            .trim_start()
            .strip_prefix('%')
            .ok_or_else(refuse)?
            .trim();
        if glob.is_empty() || glob.contains(['(', ')', '|', ',']) {
            return Err(refuse());
        }
        Ok(Filter {
            source_glob: glob.to_string(),
        })
    }

    fn matches(&self, p: &Package) -> bool {
        glob_match(&self.source_glob, &p.source)
    }
}

/// Which packages to print.
pub enum Select<'f> {
    /// `list <suite> [<name>]`.
    Name(Option<&'f str>),
    /// `listfilter <suite> <formula>`.
    Filter(&'f Filter),
}

/// The text `list`/`listfilter` print for one suite.
pub fn list(
    state: &State,
    d: &Distribution,
    component: Option<&str>,
    only_source: bool,
    select: &Select,
    format: &Format,
) -> String {
    let mut out = String::new();
    for (c, a) in Session::targets_of(d, component) {
        if only_source && a != "source" {
            continue;
        }
        let Some(t) = state.targets.get(&target_id(&d.codename, &c, &a)) else {
            continue;
        };
        for (n, p) in t {
            let keep = match select {
                Select::Name(None) => true,
                Select::Name(Some(w)) => n == w,
                Select::Filter(f) => f.matches(p),
            };
            if keep {
                format.write(&mut out, d, &c, &a, n, p);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_filters() {
        assert!(Format::parse("${package} ${version}\\n").is_ok());
        assert!(Format::parse("${$source}\\n").is_ok());
        assert!(
            Format::parse("${Maintainer}\\n")
                .unwrap_err()
                .contains("${Maintainer}")
        );
        assert_eq!(
            Filter::parse("$Source (% golang-1.*)").unwrap().source_glob,
            "golang-1.*"
        );
        assert!(Filter::parse("Package (= a)").is_err());
        assert!(Filter::parse("$Source (% a*) | $Source (% b*)").is_err());
    }
}
