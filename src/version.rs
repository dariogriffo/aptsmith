//! Debian version numbers, compared exactly as dpkg compares them.

use std::cmp::Ordering;
use std::fmt;

/// A parsed `[epoch:]upstream[-revision]` version.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub epoch: u32,
    pub upstream: String,
    /// Empty for a native version.
    pub revision: String,
    /// Whether the text had an explicit epoch (`0:1.0` keeps it on output).
    explicit_epoch: bool,
}

/// Why a version string was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionError(pub String);

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VersionError {}

impl Version {
    /// Parse with dpkg's rules (`parseversion` in lib/dpkg/parsehelp.c).
    pub fn parse(text: &str) -> Result<Version, VersionError> {
        let err = |m: &str| Err(VersionError(format!("version '{text}': {m}")));
        let s = text.trim();
        if s.is_empty() {
            return err("is empty");
        }
        if s.contains(char::is_whitespace) {
            return err("has embedded spaces");
        }
        let (epoch, explicit_epoch, rest) = match s.split_once(':') {
            Some((e, rest)) => {
                if e.is_empty() {
                    return err("epoch is empty");
                }
                if !e.bytes().all(|b| b.is_ascii_digit()) {
                    return err("epoch is not a number");
                }
                let Ok(n) = e.parse::<u32>() else {
                    return err("epoch is too big");
                };
                if n > i32::MAX as u32 {
                    return err("epoch is too big");
                }
                if rest.is_empty() {
                    return err("nothing after the colon");
                }
                (n, true, rest)
            }
            None => (0, false, s),
        };
        let (upstream, revision) = match rest.rsplit_once('-') {
            Some((u, r)) => {
                if r.is_empty() {
                    return err("revision is empty");
                }
                (u, r)
            }
            None => (rest, ""),
        };
        if upstream.is_empty() {
            return err("upstream version is empty");
        }
        // dpkg and reprepro only warn when the upstream version does not
        // start with a digit; see `starts_with_digit`.
        let ok_up = |c: char| c.is_ascii_alphanumeric() || ".-+~:".contains(c);
        if !upstream.chars().all(ok_up) {
            return err("invalid character in upstream version");
        }
        let ok_rev = |c: char| c.is_ascii_alphanumeric() || ".+~".contains(c);
        if !revision.chars().all(ok_rev) {
            return err("invalid character in revision");
        }
        Ok(Version {
            epoch,
            upstream: upstream.to_string(),
            revision: revision.to_string(),
            explicit_epoch,
        })
    }
}

impl Version {
    /// Policy says the upstream version should start with a digit; reprepro
    /// warns when it does not, and accepts it.
    pub fn starts_with_digit(&self) -> bool {
        self.upstream.as_bytes()[0].is_ascii_digit()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.epoch != 0 || self.explicit_epoch {
            write!(f, "{}:", self.epoch)?;
        }
        f.write_str(&self.upstream)?;
        if !self.revision.is_empty() {
            write!(f, "-{}", self.revision)?;
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.epoch
            .cmp(&other.epoch)
            .then_with(|| verrevcmp(&self.upstream, &other.upstream))
            .then_with(|| verrevcmp(&self.revision, &other.revision))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Weight of one character outside a digit run: `~` before everything,
/// then the end of the string, then letters, then everything else.
fn order(c: Option<u8>) -> i32 {
    match c {
        None => 0,
        Some(b'~') => -1,
        Some(c) if c.is_ascii_digit() => 0,
        Some(c) if c.is_ascii_alphabetic() => c as i32,
        Some(c) => c as i32 + 256,
    }
}

/// dpkg's `verrevcmp`.
fn verrevcmp(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    let at = |s: &[u8], k: usize| s.get(k).copied();
    let digit = |c: Option<u8>| c.is_some_and(|c| c.is_ascii_digit());
    while i < a.len() || j < b.len() {
        while (i < a.len() && !digit(at(a, i))) || (j < b.len() && !digit(at(b, j))) {
            let (ac, bc) = (order(at(a, i)), order(at(b, j)));
            if ac != bc {
                return ac.cmp(&bc);
            }
            i += 1;
            j += 1;
        }
        while at(a, i) == Some(b'0') {
            i += 1;
        }
        while at(b, j) == Some(b'0') {
            j += 1;
        }
        let mut first_diff = Ordering::Equal;
        while digit(at(a, i)) && digit(at(b, j)) {
            if first_diff == Ordering::Equal {
                first_diff = a[i].cmp(&b[j]);
            }
            i += 1;
            j += 1;
        }
        if digit(at(a, i)) {
            return Ordering::Greater;
        }
        if digit(at(b, j)) {
            return Ordering::Less;
        }
        if first_diff != Ordering::Equal {
            return first_diff;
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmp(a: &str, b: &str) -> Ordering {
        Version::parse(a).unwrap().cmp(&Version::parse(b).unwrap())
    }

    #[test]
    fn dpkg_test_cases() {
        // From dpkg's lib/dpkg/t/t-version.c.
        use Ordering::*;
        let cases = [
            ("0", "0", Equal),
            ("0", "00", Equal),
            ("1", "2", Less),
            ("2", "1", Greater),
            ("1:0", "0:0", Greater),
            ("0:1", "1:0", Less),
            ("1.0", "1.0", Equal),
            ("1.0", "1.1", Less),
            ("1.0-1", "1.0-1", Equal),
            ("1.0-1", "1.0-2", Less),
            ("1.0", "1.0-0", Equal),
            ("1.0~rc1", "1.0", Less),
            ("1.0~rc1", "1.0~rc2", Less),
            ("1.0~~", "1.0~", Less),
            ("1.0~~a", "1.0~~", Greater),
            ("1.0~", "1.0", Less),
            ("1.0+", "1.0", Greater),
            ("1.0a", "1.0", Greater),
            ("1.0a", "1.0+", Less),
            ("1.0.", "1.0", Greater),
            ("1.0-1~", "1.0-1", Less),
            ("009", "9", Equal),
            ("9", "10", Less),
            ("1.2.3", "1.2.3a", Less),
        ];
        for (a, b, want) in cases {
            assert_eq!(cmp(a, b), want, "{a} vs {b}");
            assert_eq!(cmp(b, a), want.reverse(), "{b} vs {a}");
        }
    }

    #[test]
    fn mirror_shapes() {
        use Ordering::*;
        assert_eq!(cmp("1.2-1~griffo", "1.2-1~trixie"), Less);
        assert_eq!(cmp("1.2-2~griffo", "1.2-1~trixie"), Greater);
        assert_eq!(cmp("2:1.27.0-1~griffo", "1.28.0-1~griffo"), Greater);
        // nala: Debian's native 0.18.6 sorts below ours, so ours wins.
        assert_eq!(cmp("0.18.6", "0.18.6-1~sid"), Less);
        assert_eq!(cmp("0.18.6-1~sid", "0.18.6-0"), Greater);
        assert_eq!(cmp("1.6.1-1~noble", "1.6.1-1"), Less);
    }

    #[test]
    fn parse_and_print() {
        let v = Version::parse("2:1.27.0-1~griffo").unwrap();
        assert_eq!(
            (v.epoch, v.upstream.as_str(), v.revision.as_str()),
            (2, "1.27.0", "1~griffo")
        );
        assert_eq!(v.to_string(), "2:1.27.0-1~griffo");
        assert_eq!(Version::parse("0:1.0").unwrap().to_string(), "0:1.0");
        let v = Version::parse("1.0-2-3").unwrap();
        assert_eq!((v.upstream.as_str(), v.revision.as_str()), ("1.0-2", "3"));
        assert!(!Version::parse("a1").unwrap().starts_with_digit());
        for bad in ["", ":1", "x:1", "1:", "1.0-", "1 0", "1_0", "1.0-a_b"] {
            assert!(Version::parse(bad).is_err(), "{bad:?} should be refused");
        }
    }
}
