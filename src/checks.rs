//! reprepro's checks on names, versions and file names (`checks.c`), with
//! its messages. Each refusal is the full text reprepro prints.

const IGNORE: &str = "\nTo ignore use --ignore=forbiddenchar.";

fn lowchar(c: u8, what: &str, s: &str) -> Option<String> {
    if c < b' ' {
        return Some(format!(
            "Character 0x{c:02x} not allowed within {what} '{s}'!"
        ));
    }
    if c == b'/' {
        return Some(format!("Character '/' not allowed within {what} '{s}'!"));
    }
    if c >= 0x80 {
        // reprepro also looks for overlong UTF-8 here; aptsmith refuses
        // every 8-bit character, as the mirror has none.
        return Some(format!(
            "8bit character in {what} '{s}' (aptsmith refuses these)"
        ));
    }
    None
}

/// `properpackagename`: a lower-case letter or digit, then lower-case
/// letters, digits, `+`, `-` and `.`.
pub fn package_name(s: &str) -> Result<(), String> {
    if s.is_empty() {
        return Err("Package name is not allowed to be empty!".into());
    }
    for (i, c) in s.bytes().enumerate() {
        if !(c.is_ascii_lowercase()
            || c.is_ascii_digit()
            || (i > 0 && matches!(c, b'+' | b'-' | b'.')))
        {
            if let Some(m) = lowchar(c, "package name", s) {
                return Err(m);
            }
            return Err(format!(
                "Character 0x{c:02x} not allowed in package name: '{s}'!{IGNORE}"
            ));
        }
    }
    Ok(())
}

/// `propersourcename`: as package names, and never starting with a dot.
pub fn source_name(s: &str) -> Result<(), String> {
    if s.is_empty() {
        return Err("Source name is not allowed to be empty!".into());
    }
    if s.starts_with('.') {
        return Err("Source names are not allowed to start with a dot!".into());
    }
    for (i, c) in s.bytes().enumerate() {
        if !(c.is_ascii_lowercase()
            || c.is_ascii_digit()
            || (i > 0 && matches!(c, b'+' | b'-' | b'.')))
        {
            if let Some(m) = lowchar(c, "sourcename", s) {
                return Err(m);
            }
            return Err(format!(
                "Character 0x{c:02x} not allowed in sourcename: '{s}'!{IGNORE}"
            ));
        }
    }
    Ok(())
}

/// `properversion`: digits, letters, `+-.~`, and `:` only after a leading
/// run of digits (the epoch) or once an epoch was seen.
pub fn version(s: &str) -> Result<(), String> {
    if s.is_empty() {
        return Err("A version string is empty!".into());
    }
    let (mut had_epoch, mut only_digits) = (false, true);
    for (i, c) in s.bytes().enumerate() {
        let first = i == 0;
        if c.is_ascii_digit() {
            continue;
        }
        if !first && only_digits && c == b':' {
            had_epoch = true;
            continue;
        }
        only_digits = false;
        if c.is_ascii_alphabetic() {
            continue;
        }
        if first || !(matches!(c, b'+' | b'-' | b'.' | b'~') || (had_epoch && c == b':')) {
            if let Some(m) = lowchar(c, "version", s) {
                return Err(m);
            }
            return Err(format!(
                "Character '{}' not allowed in version: '{s}'!{IGNORE}",
                c as char
            ));
        }
    }
    Ok(())
}

/// The warning reprepro prints for a version starting with a letter.
pub fn version_warning(s: &str) -> Option<String> {
    s.as_bytes().first().filter(|c| c.is_ascii_alphabetic()).map(|_| {
        format!(
            "Warning: Package version '{s}' does not start with a digit, violating 'should'-directive in policy 5.6.11"
        )
    })
}

/// `properfilename`: no empty name, no `.`/`..`, no `/`, no control
/// characters.
pub fn file_name(s: &str) -> Result<(), String> {
    if s.is_empty() {
        return Err("Error: empty filename!".into());
    }
    if s == "." || s == ".." {
        return Err(format!("File name not allowed: '{s}'!"));
    }
    for c in s.bytes() {
        if c < b' ' || c == b'/' || c >= 0x80 {
            return Err(format!(
                "Character 0x{c:02x} not allowed within filename '{s}'!"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        for ok in ["a", "0ad", "libc6", "g++", "foo-bar.baz"] {
            assert!(package_name(ok).is_ok(), "{ok}");
        }
        assert_eq!(
            package_name("UPPER").unwrap_err(),
            "Character 0x55 not allowed in package name: 'UPPER'!\nTo ignore use --ignore=forbiddenchar."
        );
        assert!(package_name(".dot").is_err());
        assert!(
            package_name("a/b")
                .unwrap_err()
                .contains("'/' not allowed within")
        );
    }

    #[test]
    fn source_names() {
        assert_eq!(
            source_name(".x").unwrap_err(),
            "Source names are not allowed to start with a dot!"
        );
        assert!(source_name("golang-1.27").is_ok());
        assert!(source_name("A").unwrap_err().contains("in sourcename: 'A'"));
    }

    #[test]
    fn versions() {
        for ok in [
            "1.0-1",
            "a1.0",
            "1:2:3-1",
            "2:1.27.0-1~griffo",
            "1.0+dfsg~rc1",
        ] {
            assert!(version(ok).is_ok(), "{ok}");
        }
        assert_eq!(
            version("1.0 -1").unwrap_err(),
            "Character ' ' not allowed in version: '1.0 -1'!\nTo ignore use --ignore=forbiddenchar."
        );
        for bad in ["1.0:2", "+1", "-1", "1_0", ""] {
            assert!(version(bad).is_err(), "{bad}");
        }
        assert!(version_warning("a1").is_some());
        assert!(version_warning("1a").is_none());
    }
}
