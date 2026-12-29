//! The mirror's real configuration (copied into tests/data) parses.

use std::path::Path;

use aptsmith::conf::Config;

const SUITES: [&str; 9] = [
    "bookworm", "trixie", "forky", "sid", "jammy", "noble", "questing", "resolute", "stonking",
];
const ALIASES: [(&str, &str); 5] = [
    ("kali-rolling", "forky"),
    ("daedalus", "bookworm"),
    ("excalibur", "trixie"),
    ("freia", "forky"),
    ("ceres", "sid"),
];
const ARCHS: [&str; 10] = [
    "source", "amd64", "arm64", "i386", "armel", "armhf", "ppc64el", "s390x", "riscv64", "loong64",
];

#[test]
fn paid_lane_conf() {
    let c = Config::load(Path::new("tests/data/mirror/reprepro/conf")).unwrap();
    assert_eq!(c.distributions.len(), 14);
    for s in SUITES {
        let d = c.distribution(s).unwrap_or_else(|| panic!("{s} missing"));
        assert!(d.pull.is_empty());
        assert_eq!(d.architectures, ARCHS);
        assert_eq!(d.components, ["main"]);
        assert_eq!(d.suite.as_deref(), Some(s));
        assert_eq!(
            d.sign_with.as_deref(),
            Some("EA0F721D231FDD3A0A17B9AC7808B4DD62C41256")
        );
    }
    for (alias, from) in ALIASES {
        let d = c
            .distribution(alias)
            .unwrap_or_else(|| panic!("{alias} missing"));
        assert_eq!(d.pull.len(), 1);
        let rule = c.pulls.iter().find(|r| r.name == d.pull[0]).unwrap();
        assert_eq!(rule.from, from, "{alias}");
    }
}

#[test]
fn free_lane_conf() {
    let c = Config::load(Path::new("tests/data/mirror/reprepro-free/conf")).unwrap();
    assert_eq!(c.distributions.len(), 9);
    assert!(c.pulls.is_empty());
    for s in SUITES {
        let d = c.distribution(s).unwrap();
        assert!(
            d.description
                .as_deref()
                .unwrap()
                .starts_with("Free lane of deb.griffo.io")
        );
    }
}
