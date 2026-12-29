//! Signing Release files with gpg, as reprepro does with `SignWith`.
//!
//! gpg runs with the caller's environment, so `GNUPGHOME` decides which
//! keyring is used. Tests always point it at a throwaway key.

use std::io::Write;
use std::process::{Command, Stdio};

/// Run gpg with `args`, feeding `input`, and return what it prints.
fn gpg(args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = Command::new("gpg")
        .args(["--batch", "--no-tty", "--yes"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot run gpg: {e}"))?;
    let mut stdin = child.stdin.take().expect("piped");
    let data = input.to_vec();
    let writer = std::thread::spawn(move || stdin.write_all(&data));
    let out = child
        .wait_with_output()
        .map_err(|e| format!("gpg failed: {e}"))?;
    let _ = writer.join();
    if !out.status.success() {
        return Err(format!(
            "gpg failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// `InRelease` (clear-signed) and `Release.gpg` (detached, armoured) for
/// the text of a Release file, signed with `key`.
pub fn sign_release(release: &[u8], key: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let inrelease = gpg(&["--local-user", key, "--clearsign"], release)?;
    let detached = gpg(&["--local-user", key, "--armor", "--detach-sign"], release)?;
    Ok((inrelease, detached))
}
