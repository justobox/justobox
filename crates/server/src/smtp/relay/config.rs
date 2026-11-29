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
    pub route: Route,
    pub token_file: PathBuf,
    pub dkim: Option<super::dkim::Signer>,
}

pub(super) enum Route {
    Relay(RelayTransport),
    Direct(super::direct::Config),
}

pub(super) struct RelayTransport {
    pub address: String,
    pub name: rustls::pki_types::ServerName<'static>,
    pub tls: Arc<rustls::ClientConfig>,
    pub auth: Option<String>,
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
    pub fn load(direct: bool) -> Result<Self, Error> {
        let sender = configuration::outbound_sender()?;
        if super::super::command::address(&sender).as_ref() != Some(&sender) {
            return Err("invalid outbound sender".into());
        }
        let route = if direct {
            Route::Direct(super::direct::Config::load(super::direct::Mode::Queued)?)
        } else {
            Route::Relay(RelayTransport::load()?)
        };
        Ok(Self {
            dkim: super::dkim::configured(&sender)?,
            sender,
            route,
            token_file: configuration::outbound_token_file()?,
        })
    }
}

impl RelayTransport {
    fn load() -> Result<Self, Error> {
        let relay = Relay::load()?;
        Ok(Self {
            address: relay.address,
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

pub(super) fn tls(ca: &Path) -> Result<Arc<rustls::ClientConfig>, Error> {
    Ok(Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(roots(ca)?)
            .with_no_client_auth(),
    ))
}

pub(super) fn roots(ca: &Path) -> Result<rustls::RootCertStore, Error> {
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
    Ok(roots)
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
