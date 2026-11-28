use crate::{
    configuration::{self, Relay, RelayCredentials},
    mailbox::Error,
};
use std::{
    io::Read,
    net::{SocketAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::Arc,
};

pub(super) struct Config {
    pub sender: String,
    pub address: String,
    pub token_file: PathBuf,
    pub name: rustls::pki_types::ServerName<'static>,
    pub tls: Arc<rustls::ClientConfig>,
    pub auth: Option<String>,
    pub dkim: Option<super::dkim::Signer>,
}

pub(super) fn secret(path: &Path, limit: usize) -> Result<String, Error> {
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
        let sender = configuration::outbound_sender()?;
        if super::super::command::address(&sender).as_ref() != Some(&sender) {
            return Err("invalid outbound sender".into());
        }
        let relay = Relay::load()?;
        Ok(Self {
            dkim: super::dkim::configured(&sender)?,
            sender,
            address: relay.address,
            token_file: configuration::outbound_token_file()?,
            name: relay.name,
            tls: tls(&relay.ca)?,
            auth: authentication(relay.credentials)?,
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

fn tls(ca: &Path) -> Result<Arc<rustls::ClientConfig>, Error> {
    let mut bytes = Vec::new();
    std::fs::File::open(ca)?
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

fn authentication(credentials: Option<RelayCredentials>) -> Result<Option<String>, Error> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let Some(credentials) = credentials else {
        return Ok(None);
    };
    let password = secret(&credentials.password, 1024)?;
    Ok(Some(
        STANDARD.encode(format!("\0{}\0{password}", credentials.user)),
    ))
}
