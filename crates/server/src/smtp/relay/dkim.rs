//! Operator-configured RSA-SHA256 signing for the strict outbound MIME subset.
use crate::{
    configuration::{self, Dkim},
    mailbox::Error,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::RsaKeyPair;
use std::{io::Read, path::Path, sync::Arc};
mod canonical;
pub mod cli;
pub mod dns;
mod keygen;
mod public_key;
pub mod store;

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
        Self::from_pem(sender, selector, &read_key(path)?)
    }

    /// Builds a signer from unencrypted RSA PKCS8 PEM bytes, applying the configured limits.
    pub(super) fn from_pem(sender: &str, selector: &str, pem: &[u8]) -> Result<Self, Error> {
        Self::validate_selector(selector)?;
        if super::super::command::address(sender).as_deref() != Some(sender) {
            return Err("invalid DKIM sender".into());
        }
        let domain = sender.split_once('@').ok_or("DKIM sender required")?.1;
        if format!("{selector}._domainkey.{domain}").len() > 253 {
            return Err("DKIM DNS name too long".into());
        }
        let Some(rustls_pemfile::Item::Pkcs8Key(der)) = rustls_pemfile::read_one(&mut &pem[..])?
        else {
            return Err("DKIM requires an unencrypted RSA PKCS8 PEM key".into());
        };
        Ok(Self {
            sender: sender.into(),
            domain: domain.into(),
            selector: selector.into(),
            key: RsaKeyPair::from_pkcs8(der.secret_pkcs8_der())
                .map_err(|_| "DKIM requires a valid 2048-4096 bit RSA key")?,
        })
    }

    /// Selectors are DNS labels or dot-separated DNS labels, at most 63 characters.
    pub(super) fn validate_selector(selector: &str) -> Result<(), Error> {
        if selector.is_empty()
            || selector.len() > 63
            || super::super::command::address(&format!("x@{selector}")).as_deref()
                != Some(&format!("x@{selector}"))
        {
            return Err("invalid DKIM selector; use DNS labels such as s1 or mail2027".into());
        }
        Ok(())
    }

    pub fn selector(&self) -> &str {
        &self.selector
    }

    /// SHA-256 of the SubjectPublicKeyInfo DER, as lowercase hex.
    pub(super) fn fingerprint(&self) -> String {
        let digest = ring::digest::digest(
            &ring::digest::SHA256,
            &public_key::spki(self.key.public().as_ref()),
        );
        digest
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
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
        self.sign_for(&self.sender, bytes)
    }

    pub(super) fn sign_for(&self, sender: &str, bytes: &[u8]) -> Result<Vec<u8>, SignError> {
        if sender.split_once('@').map(|(_, domain)| domain) != Some(self.domain.as_str())
            || !super::policy::allowed(sender, "recipient@example.invalid", bytes)
        {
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

fn read_key(path: &str) -> Result<Vec<u8>, Error> {
    let mut pem = Vec::new();
    std::fs::File::open(path)?
        .take(16385)
        .read_to_end(&mut pem)?;
    if pem.len() > 16384 {
        return Err("DKIM key too large".into());
    }
    Ok(pem)
}

pub fn configured(sender: &str) -> Result<Option<Signer>, Error> {
    Dkim::load()?
        .map(|settings| Signer::load(sender, &settings.selector, &settings.key))
        .transpose()
}

/// The signing configuration of a worker: a manually configured key, none, or the
/// managed store whose active generation is adopted between delivery attempts.
pub enum Source {
    Manual(Option<Arc<Signer>>),
    Managed(Arc<store::Store>),
}

impl Source {
    pub fn load(sender: &str) -> Result<Self, Error> {
        match configuration::DkimStore::optional_root() {
            Some(root) => Self::managed(sender, &root),
            None => Ok(Self::Manual(configured(sender)?.map(Arc::new))),
        }
    }

    /// Opens the managed store for `sender`. It refuses manual key settings alongside it
    /// and fails when no valid active generation exists, so signing never degrades.
    pub fn managed(sender: &str, root: &Path) -> Result<Self, Error> {
        if Dkim::load()?.is_some() {
            return Err(
                "use either JUSTOBOX_DKIM_GENERATIONS or JUSTOBOX_DKIM_SELECTOR with JUSTOBOX_DKIM_KEY_FILE, not both"
                    .into(),
            );
        }
        Ok(Self::Managed(Arc::new(store::Store::open(sender, root)?)))
    }

    /// The signer for one delivery attempt. Managed stores fail rather than sign with
    /// a stale or missing generation.
    pub fn signer(&self) -> Result<Option<Arc<Signer>>, Error> {
        match self {
            Self::Manual(signer) => Ok(signer.clone()),
            Self::Managed(store) => store.signer().map(Some),
        }
    }
}

pub fn record(selector: Option<String>) -> Result<(), Error> {
    if let Some(selector) = selector {
        return cli::record(&selector);
    }
    print!("{}", operator_signer()?.dns_record());
    Ok(())
}

fn operator_signer() -> Result<Signer, Error> {
    let result = configuration::outbound_sender()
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
