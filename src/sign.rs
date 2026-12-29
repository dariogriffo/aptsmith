//! Signing Release files, as reprepro does with `SignWith`.
//!
//! Two signers:
//! - [`Signer::Gpg`] runs gpg with the caller's environment, so `GNUPGHOME`
//!   decides which keyring is used. This is what the mirror does today.
//! - [`Signer::KeyFile`] (feature `sequoia`) signs in-process with Sequoia,
//!   from an unprotected secret key file, for when the key leaves gpg.
//!
//! Both write `InRelease` (clear-signed) and `Release.gpg` (detached,
//! armoured). Tests use throwaway keys only.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// How to sign.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Signer {
    #[default]
    Gpg,
    /// A secret key file, used with Sequoia.
    KeyFile(PathBuf),
}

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

/// `InRelease` and `Release.gpg` for the text of a Release file, signed
/// with the key `sign_with` names.
pub fn sign_release(
    signer: &Signer,
    release: &[u8],
    sign_with: &str,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    match signer {
        Signer::Gpg => {
            let inrelease = gpg(&["--local-user", sign_with, "--clearsign"], release)?;
            let detached = gpg(
                &["--local-user", sign_with, "--armor", "--detach-sign"],
                release,
            )?;
            Ok((inrelease, detached))
        }
        #[cfg(feature = "sequoia")]
        Signer::KeyFile(path) => sequoia::sign(path, release, sign_with),
        #[cfg(not(feature = "sequoia"))]
        Signer::KeyFile(_) => {
            Err("this aptsmith was built without the `sequoia` feature".to_string())
        }
    }
}

#[cfg(feature = "sequoia")]
mod sequoia {
    use std::io::Write;
    use std::path::Path;

    use sequoia_openpgp as openpgp;

    use openpgp::Cert;
    use openpgp::armor;
    use openpgp::parse::Parse;
    use openpgp::policy::StandardPolicy;
    use openpgp::serialize::stream::{Armorer, Message, Signer};

    /// Whether `sign_with` (a fingerprint or key ID, any case, spaces
    /// allowed) names the certificate or its signing key.
    fn names(sign_with: &str, cert: &Cert, key_hex: &[String]) -> bool {
        let want: String = sign_with
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_uppercase();
        let want = want.trim_start_matches("0X");
        !want.is_empty()
            && std::iter::once(cert.fingerprint().to_hex())
                .chain(key_hex.iter().cloned())
                .any(|h| h.ends_with(want))
    }

    pub fn sign(
        path: &Path,
        release: &[u8],
        sign_with: &str,
    ) -> Result<(Vec<u8>, Vec<u8>), String> {
        let any = |e: openpgp::anyhow::Error| format!("{}: {e}", path.display());
        let cert = Cert::from_file(path).map_err(any)?;
        let policy = StandardPolicy::new();
        let ka = cert
            .keys()
            .with_policy(&policy, None)
            .supported()
            .alive()
            .revoked(false)
            .for_signing()
            .secret()
            .next()
            .ok_or_else(|| format!("{}: no usable secret signing key", path.display()))?;
        let key_hex = vec![ka.key().fingerprint().to_hex()];
        if !names(sign_with, &cert, &key_hex) {
            return Err(format!(
                "{}: the key is {}, but SignWith is {sign_with}",
                path.display(),
                cert.fingerprint().to_hex()
            ));
        }
        let key = ka.key().clone();
        if key.secret().is_encrypted() {
            return Err(format!(
                "{}: the secret key is passphrase-protected; aptsmith needs an unprotected key file",
                path.display()
            ));
        }
        let pair = || key.clone().into_keypair().map_err(any);

        // Release.gpg: detached, armoured.
        let mut detached = Vec::new();
        {
            let m = Message::new(&mut detached);
            let m = Armorer::new(m)
                .kind(armor::Kind::Signature)
                .build()
                .map_err(any)?;
            let mut s = Signer::new(m, pair()?)
                .map_err(any)?
                .detached()
                .build()
                .map_err(any)?;
            s.write_all(release).map_err(|e| e.to_string())?;
            s.finalize().map_err(any)?;
        }
        // InRelease: clear-signed.
        let mut inrelease = Vec::new();
        {
            let m = Message::new(&mut inrelease);
            let mut s = Signer::new(m, pair()?)
                .map_err(any)?
                .cleartext()
                .build()
                .map_err(any)?;
            // As gpg does, the Release's final newline becomes the line
            // break before the signature block (which is never signed);
            // Sequoia adds that line break itself.
            let text = release.strip_suffix(b"\n").unwrap_or(release);
            s.write_all(text).map_err(|e| e.to_string())?;
            s.finalize().map_err(any)?;
        }
        Ok((inrelease, detached))
    }
}
