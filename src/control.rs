//! Debian control paragraphs (`DEBIAN/control`, `.dsc`, `Packages`): fields
//! in their original order, values exactly as written.

use std::fmt;

/// One field. `value` is everything after the colon, without the spaces
/// that follow it, and keeps continuation lines with their newlines and
/// leading space as written (`"line one\n line two"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub value: String,
}

/// A control paragraph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paragraph {
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

impl Paragraph {
    /// The value of a field, by name in any case.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name))
            .map(|f| f.value.as_str())
    }

    /// Parse every paragraph in `text`. Blank lines separate paragraphs.
    pub fn parse_all(text: &str) -> Result<Vec<Paragraph>, ParseError> {
        let mut out = Vec::new();
        let mut cur = Paragraph::default();
        for (i, line) in text.lines().enumerate() {
            let n = i + 1;
            if line.trim().is_empty() {
                if !cur.fields.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                continue;
            }
            if line.starts_with(' ') || line.starts_with('\t') {
                let Some(f) = cur.fields.last_mut() else {
                    return Err(ParseError {
                        line: n,
                        message: "continuation line without a field".into(),
                    });
                };
                f.value.push('\n');
                f.value.push_str(line);
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                return Err(ParseError {
                    line: n,
                    message: format!("not a field: {line:?}"),
                });
            };
            if name.is_empty() || name.contains(char::is_whitespace) {
                return Err(ParseError {
                    line: n,
                    message: format!("bad field name {name:?}"),
                });
            }
            cur.fields.push(Field {
                name: name.to_string(),
                value: value.trim_start_matches([' ', '\t']).trim_end().to_string(),
            });
        }
        if !cur.fields.is_empty() {
            out.push(cur);
        }
        Ok(out)
    }

    /// Parse text that must hold exactly one paragraph.
    pub fn parse_one(text: &str) -> Result<Paragraph, ParseError> {
        let mut all = Paragraph::parse_all(text)?;
        match all.len() {
            1 => Ok(all.remove(0)),
            0 => Err(ParseError {
                line: 1,
                message: "no fields".into(),
            }),
            n => Err(ParseError {
                line: 1,
                message: format!("{n} paragraphs, expected one"),
            }),
        }
    }
}

impl fmt::Display for Paragraph {
    /// `Name: value` lines, each ending in a newline.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for field in &self.fields {
            if field.value.starts_with('\n') {
                writeln!(f, "{}:{}", field.name, field.value)?;
            } else {
                writeln!(f, "{}: {}", field.name, field.value)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_continuations() {
        let t = "Package: a\nDescription: short\n long line\n .\n more\nDepends: b\n";
        let p = Paragraph::parse_one(t).unwrap();
        assert_eq!(p.fields.len(), 3);
        assert_eq!(p.get("description"), Some("short\n long line\n .\n more"));
        assert_eq!(p.to_string(), t);
    }

    #[test]
    fn empty_first_line_values() {
        let t = "Checksums-Sha256:\n abc 1 f\n def 2 g\n";
        let p = Paragraph::parse_one(t).unwrap();
        assert_eq!(p.get("Checksums-Sha256"), Some("\n abc 1 f\n def 2 g"));
        assert_eq!(p.to_string(), t);
    }

    #[test]
    fn several_paragraphs_and_errors() {
        let all = Paragraph::parse_all("\nA: 1\n\n\nB: 2\nC: 3\n\n").unwrap();
        assert_eq!(all.len(), 2);
        assert!(Paragraph::parse_one(" x\n").is_err());
        assert!(Paragraph::parse_one("nocolon\n").is_err());
        assert!(Paragraph::parse_one("A: 1\n\nB: 2\n").is_err());
        assert!(Paragraph::parse_one("\n").is_err());
    }
}
