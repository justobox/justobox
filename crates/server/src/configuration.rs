//! Configuration defaults and environment settings for the commands that use them.
use crate::mailbox::Error;
use rustls::pki_types::ServerName;
use std::{
    env,
    fs::File,
    io::{self, Read},
    net::{IpAddr, Ipv6Addr, SocketAddr},
    path::PathBuf,
};
use tungstenite::http::uri::Authority;

pub const SEND_UNDO_SECONDS: i32 = 10;
pub const SENT_RETENTION_DAYS: i32 = 30;

fn optional(name: &str) -> Result<Option<String>, Error> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => Err(format!("{name} must be UTF-8").into()),
    }
}

pub(crate) fn rspamd_origin() -> Result<Option<String>, Error> {
    Ok(optional("JUSTOBOX_RSPAMD_ORIGIN")?.filter(|value| !value.is_empty()))
}

fn required(name: &str) -> Result<String, Error> {
    optional(name)?
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{name} is required").into())
}

fn path(name: &str) -> Result<PathBuf, Error> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .ok_or_else(|| format!("{name} is required").into())
}

pub struct Database {
    pub host: String,
    pub port: u16,
    password_file: PathBuf,
}

impl Database {
    pub fn load() -> Result<Self, Error> {
        let port = optional("JUSTOBOX_DB_PORT")?.map_or(Ok(5432), |value| value.parse())?;
        if port == 0 {
            return Err("database port must be nonzero".into());
        }
        Ok(Self {
            host: optional("JUSTOBOX_DB_HOST")?.unwrap_or_else(|| "db".into()),
            port,
            password_file: path("JUSTOBOX_DB_PASSWORD_FILE")?,
        })
    }

    pub fn password(&self) -> Result<Vec<u8>, Error> {
        let mut password = Vec::new();
        File::open(&self.password_file)?
            .take(1025)
            .read_to_end(&mut password)?;
        if password.is_empty() || password.len() > 1024 {
            return Err("invalid database secret length".into());
        }
        Ok(password)
    }
}

pub struct Http {
    pub bind: String,
    pub origin: Origin,
}

impl Http {
    pub fn load() -> Result<Self, Error> {
        Ok(Self {
            bind: optional("JUSTOBOX_BIND")?.unwrap_or_else(|| "0.0.0.0:8080".into()),
            origin: Origin::load()?,
        })
    }
}

pub fn https_enabled() -> Result<bool, Error> {
    match optional("JUSTOBOX_HTTPS")?.as_deref() {
        None | Some("0") => Ok(false),
        Some("1") => Ok(true),
        Some(_) => Err("JUSTOBOX_HTTPS must be 0 or 1".into()),
    }
}

/// The published web folder that provides the browser assets.
pub struct Web {
    pub dir: PathBuf,
}

impl Web {
    pub fn load() -> Result<Self, Error> {
        let dir = env::var_os("JUSTOBOX_WEB_DIR")
            .filter(|value| !value.as_os_str().is_empty())
            .map_or_else(default_dir, PathBuf::from);
        Ok(Self { dir })
    }
}

fn default_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(std::path::Path::parent)
        .map_or_else(|| PathBuf::from("web"), |dir| dir.join("web"))
}

pub struct Origin(String);

impl Origin {
    pub fn load() -> Result<Self, Error> {
        Self::parse(
            optional("JUSTOBOX_BROWSER_ORIGIN")?
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "http://127.0.0.1:8080".into()),
        )
    }

    fn parse(value: String) -> Result<Self, Error> {
        let authority = value
            .strip_prefix("http://")
            .or_else(|| value.strip_prefix("https://"))
            .filter(|authority| !authority.contains('@'))
            .ok_or("expected an HTTP(S) browser origin")?;
        let authority = authority.parse::<Authority>()?;
        let host = authority.host();
        let suffix = &authority.as_str()[host.len()..];
        if !valid_origin_host(host) || !valid_origin_port(suffix) {
            return Err("invalid browser origin host or port".into());
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn matches(&self, value: &str) -> bool {
        self.0 == value
            || loopback_origin(&self.0).is_some_and(|origin| loopback_origin(value) == Some(origin))
    }

    pub fn allows_setup(&self) -> bool {
        self.is_secure() || loopback_origin(&self.0).is_some()
    }

    pub fn is_secure(&self) -> bool {
        self.0.starts_with("https://")
    }
}

fn loopback_origin(value: &str) -> Option<(&str, u16)> {
    let (scheme, authority) = value.split_once("://")?;
    let default_port = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    if authority.contains('@') {
        return None;
    }
    let authority = authority.parse::<Authority>().ok()?;
    let host = authority.host();
    let suffix = &authority.as_str()[host.len()..];
    let loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    (loopback && valid_origin_port(suffix))
        .then(|| (scheme, authority.port_u16().unwrap_or(default_port)))
}

fn valid_origin_host(host: &str) -> bool {
    if let Some(ip) = host
        .strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
    {
        ip.parse::<Ipv6Addr>().is_ok()
    } else {
        !host.is_empty() && !host.contains(['[', ']'])
    }
}

fn valid_origin_port(suffix: &str) -> bool {
    suffix.is_empty()
        || suffix.strip_prefix(':').is_some_and(|port| {
            port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok()
        })
}

pub(super) fn smtp_bind() -> Result<String, Error> {
    Ok(optional("JUSTOBOX_SMTP_BIND")?.unwrap_or_else(|| "0.0.0.0:2525".into()))
}

pub(super) fn submission_bind() -> Result<String, Error> {
    Ok(optional("JUSTOBOX_SUBMISSION_BIND")?.unwrap_or_else(|| "127.0.0.1:2465".into()))
}

pub(super) struct CertificateFiles {
    pub cert: PathBuf,
    pub key: PathBuf,
}

impl CertificateFiles {
    pub fn load() -> Result<Self, Error> {
        Ok(Self {
            cert: path("JUSTOBOX_TLS_CERT_FILE")?,
            key: path("JUSTOBOX_TLS_KEY_FILE")?,
        })
    }
}

pub(super) struct CertificateStore {
    pub root: PathBuf,
    pub hostname: ServerName<'static>,
    pub trust: PathBuf,
}

impl CertificateStore {
    pub fn load(root: PathBuf) -> Result<Self, Error> {
        Ok(Self {
            root,
            hostname: required("JUSTOBOX_TLS_HOSTNAME")?.try_into()?,
            trust: path("JUSTOBOX_TLS_TRUST_FILE")?,
        })
    }

    pub fn optional_root() -> Option<PathBuf> {
        env::var_os("JUSTOBOX_TLS_GENERATIONS").map(Into::into)
    }

    pub fn root() -> Result<PathBuf, Error> {
        path("JUSTOBOX_TLS_GENERATIONS")
    }
}

pub(super) fn outbound_sender() -> Result<String, Error> {
    required("JUSTOBOX_OUTBOUND_SENDER")
}

pub fn outbound_domain() -> Result<Option<String>, Error> {
    let domain = optional("JUSTOBOX_OUTBOUND_DOMAIN")?;
    if let Some(domain) = &domain {
        if crate::smtp::normalize_address(&format!("sender@{domain}")).is_none() {
            return Err("JUSTOBOX_OUTBOUND_DOMAIN must contain a valid domain".into());
        }
    }
    Ok(domain)
}

pub(super) fn outbound_token_file() -> Result<PathBuf, Error> {
    path("JUSTOBOX_OUTBOUND_TOKEN_FILE")
}

pub(super) struct Relay {
    pub address: String,
    pub name: ServerName<'static>,
    pub ca: PathBuf,
    pub credentials: Option<RelayCredentials>,
}

pub(super) struct RelayCredentials {
    pub user: String,
    pub password: PathBuf,
}

impl Relay {
    pub fn load() -> Result<Self, Error> {
        Ok(Self {
            address: required("JUSTOBOX_RELAY_ADDRESS")?,
            name: required("JUSTOBOX_RELAY_NAME")?.try_into()?,
            ca: path("JUSTOBOX_RELAY_CA_FILE")?,
            credentials: relay_credentials()?,
        })
    }
}

fn relay_credentials() -> Result<Option<RelayCredentials>, Error> {
    match (
        optional("JUSTOBOX_RELAY_USERNAME")?,
        env::var_os("JUSTOBOX_RELAY_PASSWORD_FILE"),
    ) {
        (None, None) => Ok(None),
        (Some(user), Some(password))
            if !user.is_empty() && user.len() <= 254 && !user.chars().any(char::is_control) =>
        {
            Ok(Some(RelayCredentials {
                user,
                password: password.into(),
            }))
        }
        _ => Err("relay username and password file must be supplied together".into()),
    }
}

pub(super) struct Dkim {
    pub selector: String,
    pub key: String,
}

impl Dkim {
    pub fn load() -> Result<Option<Self>, Error> {
        match (
            optional("JUSTOBOX_DKIM_SELECTOR")?,
            optional("JUSTOBOX_DKIM_KEY_FILE")?,
        ) {
            (None, None) => Ok(None),
            (Some(selector), Some(key)) => Ok(Some(Self { selector, key })),
            _ => Err("DKIM selector and key must be supplied together".into()),
        }
    }
}

pub struct DkimStore;

impl DkimStore {
    pub fn optional_root() -> Option<PathBuf> {
        env::var_os("JUSTOBOX_DKIM_GENERATIONS")
            .filter(|value| !value.is_empty())
            .map(Into::into)
    }

    pub fn root() -> Result<PathBuf, Error> {
        Self::optional_root().ok_or_else(|| {
            "JUSTOBOX_DKIM_GENERATIONS must name the private DKIM key directory".into()
        })
    }
}

pub(super) fn dns_resolver() -> Result<SocketAddr, Error> {
    dns_resolvers()?
        .first()
        .copied()
        .ok_or_else(|| "invalid DNS resolver configuration".into())
}

/// One to three trusted DNS resolvers; managed DKIM checks confirm publication
/// through each of them.
pub fn dns_resolvers() -> Result<Vec<SocketAddr>, Error> {
    let servers: Vec<SocketAddr> = required("JUSTOBOX_DNS_SERVER")?
        .split(',')
        .map(str::trim)
        .map(|server| server.parse::<SocketAddr>())
        .collect::<Result<_, _>>()?;
    if servers.is_empty()
        || servers.len() > 3
        || servers
            .iter()
            .any(|server| server.port() == 0 || server.ip().is_unspecified())
    {
        return Err("invalid DNS resolver configuration".into());
    }
    Ok(servers)
}

pub(crate) struct S3 {
    pub bucket: String,
    pub endpoint: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
    pub local: bool,
}

impl S3 {
    pub fn load() -> io::Result<Self> {
        let bucket = s3_required("JUSTOBOX_S3_BUCKET")?;
        let endpoint = s3_required("JUSTOBOX_S3_ENDPOINT")?;
        let region = s3_required("JUSTOBOX_S3_REGION")?;
        let access_key = s3_required("JUSTOBOX_S3_ACCESS_KEY")?;
        let secret_key = s3_required("JUSTOBOX_S3_SECRET_KEY")?;
        let local = endpoint == "http://rustfs:9000"
            || endpoint
                .strip_prefix("http://127.0.0.1:")
                .is_some_and(|port| port.parse::<u16>().is_ok());
        if !local && !endpoint.starts_with("https://") {
            return Err(io::Error::other(
                "JUSTOBOX_S3_ENDPOINT must use HTTPS for external storage",
            ));
        }
        Ok(Self {
            bucket,
            endpoint,
            region,
            access_key,
            secret_key,
            local,
        })
    }
}

fn s3_required(name: &str) -> io::Result<String> {
    env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| io::Error::other(format!("Set {name} to configure S3 storage")))
}

#[cfg(test)]
mod origin_tests {
    use super::Origin;

    #[test]
    fn loopback_aliases_share_the_configured_scheme_and_port() {
        let origin = Origin::parse("http://127.0.0.1:8080".into()).unwrap();
        assert!(origin.matches("http://localhost:8080"));
        assert!(origin.matches("http://[::1]:8080"));
        assert!(!origin.matches("http://localhost:8081"));
        assert!(!origin.matches("https://localhost:8080"));
        assert!(!origin.matches("http://localhost.example:8080"));
        assert!(!origin.matches("http://localhost:8080/path"));
    }
}
