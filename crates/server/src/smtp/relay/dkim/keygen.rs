use crate::mailbox::Error;
use std::process::{Command, Stdio};

pub(super) fn pem() -> Result<Vec<u8>, Error> {
    let output = Command::new("openssl")
        .args([
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "DKIM key generation requires OpenSSL on the operator PATH")?;
    if !output.status.success() {
        return Err("OpenSSL could not generate the DKIM key".into());
    }
    Ok(output.stdout)
}
