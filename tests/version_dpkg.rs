//! Version comparison agrees with `dpkg --compare-versions` on thousands of
//! random pairs.

use std::cmp::Ordering;
use std::process::Command;

use aptsmith::version::Version;

/// xorshift64*: a small fixed-seed generator, so failures repeat.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick(&mut self, set: &[u8]) -> char {
        set[self.below(set.len())] as char
    }
}

/// A random valid version, biased towards the shapes that are hard to get
/// right: tildes, leading zeros, letters next to digits, epochs.
fn random_version(r: &mut Rng) -> String {
    const DIGITS: &[u8] = b"0012345679";
    const MIXED: &[u8] = b"00119.~+abz";
    let mut s = String::new();
    if r.below(5) == 0 {
        s.push_str(&format!("{}:", r.below(3)));
    }
    s.push(r.pick(DIGITS));
    for _ in 0..r.below(6) {
        s.push(r.pick(MIXED));
    }
    if r.below(3) != 0 {
        s.push('-');
        s.push(r.pick(MIXED));
        for _ in 0..r.below(4) {
            s.push(r.pick(MIXED));
        }
    }
    s
}

fn dpkg(a: &str, op: &str, b: &str) -> bool {
    Command::new("dpkg")
        .args(["--compare-versions", a, op, b])
        .status()
        .expect("cannot run dpkg")
        .success()
}

fn dpkg_cmp(a: &str, b: &str) -> Ordering {
    if dpkg(a, "lt", b) {
        Ordering::Less
    } else if dpkg(a, "eq", b) {
        Ordering::Equal
    } else {
        Ordering::Greater
    }
}

#[test]
fn agrees_with_dpkg() {
    let mut r = Rng(0x5eed_1234_abcd_0001);
    let mut checked = 0;
    while checked < 2000 {
        let (a, b) = (random_version(&mut r), random_version(&mut r));
        let (Ok(va), Ok(vb)) = (Version::parse(&a), Version::parse(&b)) else {
            panic!("generator made an invalid version: {a} or {b}");
        };
        assert_eq!(va.cmp(&vb), dpkg_cmp(&a, &b), "{a} vs {b}");
        checked += 1;
    }
}
