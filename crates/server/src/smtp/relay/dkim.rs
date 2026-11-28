//! Operator-configured RSA-SHA256 signing for the strict outbound MIME subset.
use crate::mailbox::Error;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::RsaKeyPair;
use std::io::Read;
mod canonical;
pub mod dns;
mod public_key;

#[derive(Debug)]
pub enum SignError {
    Unsupported,
    Unavailable,
}

impl std::fmt::Display for SignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "message outside DKIM outbound subset",
            Self::Unavailable => "DKIM signing temporarily unavailable",
        })
    }
}
impl std::error::Error for SignError {}

pub struct Signer {
    sender: String,
    domain: String,
    selector: String,
    key: RsaKeyPair,
}

impl Signer {
    pub fn load(sender: &str, selector: &str, path: &str) -> Result<Self, Error> {
        if super::super::command::address(sender).as_deref() != Some(sender)
            || selector.len() > 63
            || super::super::command::address(&format!("x@{selector}")).is_none()
        {
            return Err("invalid DKIM sender or selector".into());
        }
        let domain = sender.split_once('@').ok_or("DKIM sender required")?.1;
        if format!("{selector}._domainkey.{domain}").len() > 253 {
            return Err("DKIM DNS name too long".into());
        }
        let key = read_key(path)?;
        Ok(Self {
            sender: sender.into(),
            domain: domain.into(),
            selector: selector.into(),
            key,
        })
    }

    pub fn dns_record(&self) -> String {
        let value = format!(
            "v=DKIM1; k=rsa; p={}",
            STANDARD.encode(public_key::spki(self.key.public().as_ref()))
        );
        let mut text = format!("{}. IN TXT (\n", self.dns_name());
        for chunk in value.as_bytes().chunks(240) {
            text.push_str(&format!(
                "  \"{}\"\n",
                std::str::from_utf8(chunk).expect("base64")
            ));
        }
        text.push_str(")\n");
        text
    }

    fn dns_name(&self) -> String {
        format!("{}._domainkey.{}", self.selector, self.domain)
    }

    pub fn sign(&self, bytes: &[u8]) -> Result<Vec<u8>, SignError> {
        if !super::policy::allowed(&self.sender, "recipient@example.invalid", bytes) {
            return Err(SignError::Unsupported);
        }
        let end = bytes
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or(SignError::Unsupported)?;
        let (names, mut input) =
            canonical::headers(&bytes[..end]).map_err(|_| SignError::Unsupported)?;
        let hash = STANDARD.encode(
            ring::digest::digest(&ring::digest::SHA256, canonical::body(&bytes[end + 4..]))
                .as_ref(),
        );
        let header = format!(
            "DKIM-Signature: v=1; a=rsa-sha256; c=relaxed/simple;\r\n d={}; s={};\r\n h={};\r\n bh={};\r\n b=",
            self.domain, self.selector, names, hash,
        );
        // The signature header is hashed without its final CRLF and with b= empty.
        input.extend_from_slice(canonical::header(&header).as_bytes());
        let mut signature = vec![0; self.key.public().modulus_len()];
        self.key
            .sign(
                &ring::signature::RSA_PKCS1_SHA256,
                &ring::rand::SystemRandom::new(),
                &input,
                &mut signature,
            )
            .map_err(|_| SignError::Unavailable)?;
        let encoded = STANDARD.encode(signature);
        let folded = encoded
            .as_bytes()
            .chunks(64)
            .map(|part| std::str::from_utf8(part).expect("base64"))
            .collect::<Vec<_>>()
            .join("\r\n ");
        let mut signed = format!("{header}{folded}\r\n").into_bytes();
        signed.extend_from_slice(bytes);
        Ok(signed)
    }
}

fn read_key(path: &str) -> Result<RsaKeyPair, Error> {
    let mut pem = Vec::new();
    std::fs::File::open(path)?
        .take(16385)
        .read_to_end(&mut pem)?;
    if pem.len() > 16384 {
        return Err("DKIM key too large".into());
    }
    let Some(rustls_pemfile::Item::Pkcs8Key(der)) = rustls_pemfile::read_one(&mut &pem[..])? else {
        return Err("DKIM requires an unencrypted RSA PKCS8 PEM key".into());
    };
    RsaKeyPair::from_pkcs8(der.secret_pkcs8_der())
        .map_err(|_| "DKIM requires a valid 2048-4096 bit RSA key".into())
}

pub fn configured(sender: &str) -> Result<Option<Signer>, Error> {
    match (
        std::env::var_os("JUSTOBOX_DKIM_SELECTOR"),
        std::env::var_os("JUSTOBOX_DKIM_KEY_FILE"),
    ) {
        (None, None) => Ok(None),
        (Some(selector), Some(path)) => Ok(Some(Signer::load(
            sender,
            selector.to_str().ok_or("invalid DKIM selector")?,
            path.to_str().ok_or("invalid DKIM key path")?,
        )?)),
        _ => Err("DKIM selector and key must be supplied together".into()),
    }
}

pub fn record() -> Result<(), Error> {
    print!("{}", operator_signer()?.dns_record());
    Ok(())
}

fn operator_signer() -> Result<Signer, Error> {
    let result = std::env::var("JUSTOBOX_OUTBOUND_SENDER")
        .map_err(Into::into)
        .and_then(|sender| configured(&sender))
        .and_then(|signer| signer.ok_or_else(|| "DKIM configuration required".into()));
    match result {
        Ok(signer) => Ok(signer),
        Err(_) => {
            eprintln!("DKIM: set a valid JUSTOBOX_OUTBOUND_SENDER, JUSTOBOX_DKIM_SELECTOR and readable JUSTOBOX_DKIM_KEY_FILE (unencrypted RSA PKCS8 PEM, 2048-4096 bits, at most 16 KiB).");
            Err("invalid DKIM configuration".into())
        }
    }
}
