use crate::mailbox::Error;
use std::{
    io::Read,
    net::{SocketAddr, ToSocketAddrs},
    sync::Arc,
};

pub(super) struct Config {
    pub sender: String,
    pub address: String,
    pub name: rustls::pki_types::ServerName<'static>,
    pub tls: Arc<rustls::ClientConfig>,
    pub auth: Option<String>,
    pub dkim: Option<super::dkim::Signer>,
}

pub(super) fn secret(path: &str, limit: usize) -> Result<String, Error> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > limit || bytes.iter().any(|b| b.is_ascii_control()) {
        return Err("invalid outbound secret".into());
    }
    Ok(String::from_utf8(bytes)?)
}

impl Config {
    pub fn load() -> Result<Self, Error> {
        let sender = std::env::var("JUSTOBOX_OUTBOUND_SENDER")?;
        if super::super::command::address(&sender).as_ref() != Some(&sender) {
            return Err("invalid outbound sender".into());
        }
        Ok(Self {
            dkim: super::dkim::configured(&sender)?,
            sender,
            address: std::env::var("JUSTOBOX_RELAY_ADDRESS")?,
            name: std::env::var("JUSTOBOX_RELAY_NAME")?.try_into()?,
            tls: tls()?,
            auth: authentication()?,
        })
    }

    pub fn addresses(&self) -> Result<Vec<SocketAddr>, Error> {
        let addresses: Vec<_> = self.address.to_socket_addrs()?.take(4).collect();
        if addresses.is_empty() {
            return Err("relay address unavailable".into());
        }
        Ok(addresses)
    }
}

fn tls() -> Result<Arc<rustls::ClientConfig>, Error> {
    let mut bytes = Vec::new();
    std::fs::File::open(std::env::var("JUSTOBOX_RELAY_CA_FILE")?)?
        .take(262145)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 262144 {
        return Err("relay CA bundle too large".into());
    }
    let mut roots = rustls::RootCertStore::empty();
    for certificate in rustls_pemfile::certs(&mut &bytes[..]) {
        roots.add(certificate?)?;
    }
    if roots.is_empty() {
        return Err("relay CA bundle empty".into());
    }
    Ok(Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    ))
}

fn authentication() -> Result<Option<String>, Error> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    match (
        std::env::var("JUSTOBOX_RELAY_USERNAME").ok(),
        std::env::var("JUSTOBOX_RELAY_PASSWORD_FILE").ok(),
    ) {
        (None, None) => Ok(None),
        (Some(user), Some(path))
            if !user.is_empty() && user.len() <= 254 && !user.chars().any(char::is_control) =>
        {
            let password = secret(&path, 1024)?;
            Ok(Some(STANDARD.encode(format!("\0{user}\0{password}"))))
        }
        _ => Err("relay username and password file must be supplied together".into()),
    }
}
