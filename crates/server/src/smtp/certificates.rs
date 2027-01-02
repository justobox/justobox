use crate::{
    configuration::{CertificateFiles, CertificateStore},
    mailbox::Error,
};
use rustls::{
    client::{verify_server_cert_signed_by_trust_anchor, verify_server_name},
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::ParsedCertificate,
    RootCertStore, ServerConfig,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

const PEM_LIMIT: usize = 65_536;
pub mod status;

pub(super) fn read(path: &Path, limit: usize, managed: bool) -> Result<Vec<u8>, Error> {
    let metadata = fs::symlink_metadata(path)?;
    if !(metadata.is_file() || !managed && metadata.is_symlink() && fs::metadata(path)?.is_file()) {
        return Err("invalid certificate file".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("certificate file too large".into());
    }
    Ok(bytes)
}

fn directory(path: &Path) -> Result<(), Error> {
    if !fs::symlink_metadata(path)?.is_dir() || fs::canonicalize(path)? != path {
        return Err("invalid certificate directory".into());
    }
    Ok(())
}

pub(super) struct Generation {
    config: Arc<ServerConfig>,
    checked: Option<(UnixTime, bool)>,
    chain: Vec<CertificateDer<'static>>,
    anchors: Arc<RootCertStore>,
}

impl Generation {
    fn expires_at(&self) -> Result<u64, Error> {
        let future = UnixTime::since_unix_epoch(Duration::from_secs(u64::MAX));
        match self.verify_time_and_chain(future) {
            Err(error) => match error.downcast_ref::<rustls::Error>() {
                Some(rustls::Error::InvalidCertificate(
                    rustls::CertificateError::ExpiredContext { not_after, .. },
                )) => Ok(not_after.as_secs()),
                _ => Err("certificate expiry unavailable".into()),
            },
            Ok(()) => Err("certificate expiry unavailable".into()),
        }
    }

    fn load(cert: &[u8], key: &[u8]) -> Result<Self, Error> {
        let chain = rustls_pemfile::certs(&mut &cert[..]).collect::<Result<Vec<_>, _>>()?;
        let key = rustls_pemfile::private_key(&mut &key[..])?.ok_or("TLS key missing")?;
        let config = ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(chain.clone(), key)?;
        Ok(Self {
            config: Arc::new(config),
            checked: None,
            chain,
            anchors: Arc::new(RootCertStore::empty()),
        })
    }

    fn managed(
        cert: &[u8],
        key: &[u8],
        hostname: &ServerName<'_>,
        anchors: Arc<RootCertStore>,
    ) -> Result<Self, Error> {
        let mut generation = Self::load(cert, key)?;
        for cert in &generation.chain {
            ParsedCertificate::try_from(cert)?;
        }
        generation.anchors = anchors;
        let leaf = ParsedCertificate::try_from(&generation.chain[0])?;
        verify_server_name(&leaf, hostname)?;
        if !generation.is_valid() {
            return Err("invalid certificate chain or validity period".into());
        }
        Ok(generation)
    }

    fn is_valid(&mut self) -> bool {
        let now = UnixTime::now();
        if let Some((checked, valid)) = self.checked {
            if checked == now {
                return valid;
            }
        }
        let valid = self.verify_time_and_chain(now).is_ok();
        self.checked = Some((now, valid));
        valid
    }

    fn verify_time_and_chain(&self, now: UnixTime) -> Result<(), Error> {
        let leaf = ParsedCertificate::try_from(&self.chain[0])?;
        let intermediates = &self.chain[1..];
        verify_server_cert_signed_by_trust_anchor(
            &leaf,
            &self.anchors,
            intermediates,
            now,
            rustls::crypto::ring::default_provider()
                .signature_verification_algorithms
                .all,
        )?;
        Ok(())
    }
}

struct Store {
    root: PathBuf,
    hostname: ServerName<'static>,
    anchors: Arc<RootCertStore>,
}

pub(super) fn private_root(root: &Path) -> Result<PathBuf, Error> {
    let canonical = fs::canonicalize(root)?;
    let metadata = fs::symlink_metadata(root)?;
    if !metadata.is_dir() {
        return Err("invalid certificate store".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("certificate store must be private".into());
        }
    }
    Ok(canonical)
}

impl Store {
    fn open(settings: CertificateStore) -> Result<Self, Error> {
        let canonical = private_root(&settings.root)?;
        let pem = read(&settings.trust, 1024 * 1024, false)?;
        let mut anchors = RootCertStore::empty();
        for cert in rustls_pemfile::certs(&mut &pem[..]) {
            anchors.add(cert?)?;
        }
        if anchors.is_empty() {
            return Err("TLS trust store is empty".into());
        }
        Ok(Self {
            root: canonical,
            hostname: settings.hostname,
            anchors: Arc::new(anchors),
        })
    }

    fn active(&self) -> Result<String, Error> {
        let name = String::from_utf8(read(&self.root.join("active"), 64, true)?)?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err("invalid certificate generation".into());
        }
        Ok(name)
    }

    fn generation(&self, name: &str) -> Result<Generation, Error> {
        let path = self.root.join(name);
        directory(&path)?;
        let cert = read(&path.join("cert.pem"), PEM_LIMIT, true)?;
        let key = read(&path.join("key.pem"), PEM_LIMIT, true)?;
        Generation::managed(&cert, &key, &self.hostname, Arc::clone(&self.anchors))
    }

    fn refresh(&self, active: &mut String, current: &Mutex<Generation>) -> Result<(), Error> {
        let name = self.active()?;
        if name != *active {
            let generation = self.generation(&name)?;
            *current.lock().expect("certificate lock poisoned") = generation;
            *active = name;
        }
        Ok(())
    }
}

pub struct Source(CertificateSource);

enum CertificateSource {
    Manual(Arc<ServerConfig>),
    Managed(Arc<Mutex<Generation>>),
}

impl Source {
    pub fn load() -> Result<Self, Error> {
        CertificateSource::load().map(Self)
    }

    pub fn snapshot(&self) -> Option<Arc<ServerConfig>> {
        self.0.snapshot()
    }
}

impl CertificateSource {
    fn load() -> Result<Self, Error> {
        let Some(root) = CertificateStore::optional_root() else {
            let (cert, key) = inputs()?;
            return Ok(Self::Manual(Generation::load(&cert, &key)?.config));
        };
        let store = Store::open(CertificateStore::load(root)?)?;
        let mut active = store.active()?;
        let current = Arc::new(Mutex::new(store.generation(&active)?));
        let mut status = status::Snapshot::new(&active, &current)?;
        status.write(&store.root)?;
        let reload = Arc::clone(&current);
        std::thread::spawn(move || {
            let mut failed = false;
            let mut status_failed = false;
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let rejected = store.refresh(&mut active, &reload).is_err();
                let unavailable = status
                    .update(&active, &reload, rejected)
                    .and_then(|()| status.write(&store.root))
                    .is_err();
                if unavailable && !status_failed {
                    eprintln!("justobox: certificate status unavailable");
                }
                status_failed = unavailable;
                if rejected && !failed {
                    eprintln!("justobox: certificate reload rejected");
                }
                failed = rejected;
            }
        });
        Ok(Self::Managed(current))
    }

    fn snapshot(&self) -> Option<Arc<ServerConfig>> {
        match self {
            Self::Manual(config) => Some(Arc::clone(config)),
            Self::Managed(current) => {
                let mut generation = current.lock().expect("certificate lock poisoned");
                generation
                    .is_valid()
                    .then(|| Arc::clone(&generation.config))
            }
        }
    }
}

fn inputs() -> Result<(Vec<u8>, Vec<u8>), Error> {
    let files = CertificateFiles::load()?;
    let cert = read(&files.cert, PEM_LIMIT, false)?;
    let key = read(&files.key, PEM_LIMIT, false)?;
    Ok((cert, key))
}

pub fn install() -> Result<(), Error> {
    let store = Store::open(CertificateStore::load(CertificateStore::root()?)?)?;
    let (cert, key) = inputs()?;
    Generation::managed(&cert, &key, &store.hostname, Arc::clone(&store.anchors))?;
    let name = generation_id()?;
    let path = store.root.join(&name);
    fs::create_dir(&path)?;
    let pending = store.root.join(format!("pending-{name}"));
    let result = publish(&store.root, &path, &pending, &name, &cert, &key);
    if result.is_err() {
        let _ = fs::remove_file(&pending);
        let _ = fs::remove_file(path.join("key.pem"));
        let _ = fs::remove_file(path.join("cert.pem"));
        let _ = fs::remove_dir(&path);
    }
    result?;
    sync_directory(&store.root)
}

/// A random 32-hex identifier for an immutable stored generation.
pub(super) fn generation_id() -> Result<String, Error> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| "generation randomness unavailable")?;
    Ok(format!("{:032x}", u128::from_be_bytes(random)))
}

fn publish(
    root: &Path,
    path: &Path,
    pending: &Path,
    name: &str,
    cert: &[u8],
    key: &[u8],
) -> Result<(), Error> {
    write_new(&path.join("cert.pem"), cert)?;
    write_new(&path.join("key.pem"), key)?;
    sync_directory(path)?;
    write_new(pending, name.as_bytes())?;
    sync_directory(root)?;
    fs::rename(pending, root.join("active"))?;
    Ok(())
}

pub(super) fn write_new(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn sync_directory(path: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
