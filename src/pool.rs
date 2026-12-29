//! Pool paths, as reprepro names them.

/// `pool/<component>/<prefix>/<source>`: the prefix is `lib` plus the next
/// letter for sources starting with `lib` (and longer than that), otherwise
/// the first letter.
pub fn source_dir(component: &str, source: &str) -> String {
    let b = source.as_bytes();
    if b.len() > 3 && source.starts_with("lib") {
        format!("pool/{component}/lib{}/{source}", b[3] as char)
    } else {
        format!("pool/{component}/{}/{source}", b[0] as char)
    }
}

/// The pool path of a file belonging to `source`.
pub fn file_key(component: &str, source: &str, file_name: &str) -> String {
    format!("{}/{file_name}", source_dir(component, source))
}

/// A binary package's file name in the pool: `<name>_<version>_<arch>.deb`,
/// the version without its epoch. Not the name the file was staged under.
pub fn binary_file_name(name: &str, version: &str, arch: &str) -> String {
    let v = version.split_once(':').map_or(version, |(_, v)| v);
    format!("{name}_{v}_{arch}.deb")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes() {
        assert_eq!(source_dir("main", "nala"), "pool/main/n/nala");
        assert_eq!(source_dir("main", "libfoo"), "pool/main/libf/libfoo");
        assert_eq!(source_dir("main", "lib"), "pool/main/l/lib");
        assert_eq!(source_dir("main", "lib2geom"), "pool/main/lib2/lib2geom");
        assert_eq!(
            file_key("main", "golang-defaults", "x.dsc"),
            "pool/main/g/golang-defaults/x.dsc"
        );
    }

    #[test]
    fn binary_names() {
        assert_eq!(
            binary_file_name("go", "2:1.27-1~griffo", "amd64"),
            "go_1.27-1~griffo_amd64.deb"
        );
        assert_eq!(binary_file_name("a", "1.0", "all"), "a_1.0_all.deb");
    }
}
