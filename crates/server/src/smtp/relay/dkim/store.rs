//! Operator-managed DKIM key generations in one private directory. The `active` pointer
//! is the only authority for signing; each generation records its own publication history.
use super::{dns::verify, keygen, Signer};
use crate::{
    mailbox::Error,
    smtp::certificates::{generation_id, private_root, read, sync_directory, write_new},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

const MANIFEST_LIMIT: usize = 4096;
const MAX_GENERATIONS: usize = 16;
const MAX_OBSERVATIONS: usize = 8;
pub const REQUIRED_RESOLVERS: usize = 2;

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    version: u8,
    selector: String,
    domain: String,
    sender: String,
    fingerprint: String,
    created: u64,
    observations: Vec<Observation>,
    last_activation: Option<u64>,
    retired: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Observation {
    resolver: String,
    at: u64,
}

impl Manifest {
    fn new(selector: &str, located: &Located, fingerprint: String) -> Self {
        Self {
            version: 1,
            selector: selector.into(),
            domain: located.domain.clone(),
            sender: located.sender.clone(),
            fingerprint,
            created: now(),
            observations: Vec::new(),
            last_activation: None,
            retired: None,
        }
    }

    fn observe(&mut self, resolver: String) {
        self.observations.retain(|seen| seen.resolver != resolver);
        self.observations.push(Observation {
            resolver,
            at: now(),
        });
        if self.observations.len() > MAX_OBSERVATIONS {
            self.observations.remove(0);
        }
    }

    fn state(&self, active: bool) -> &'static str {
        match (active, self.last_activation, self.retired) {
            (true, _, _) => "active",
            (false, _, Some(_)) => "retired",
            (false, Some(_), None) => "retiring",
            (false, None, None) if self.observations.is_empty() => "prepared",
            (false, None, None) => "observed",
        }
    }
}

/// A store bound to one sending domain. The worker holds it and adopts the active
/// generation between delivery attempts; it never signs when none can be loaded.
pub struct Store {
    located: Located,
    current: Mutex<(String, Arc<Signer>)>,
}

impl Store {
    pub fn open(sender: &str, root: &Path) -> Result<Self, Error> {
        let located = Located::at(sender, root)?;
        let active = located.active_id()?;
        let manifest = located.manifest(&active)?;
        let signer = Arc::new(located.signer(&active, &manifest)?);
        Ok(Self {
            located,
            current: Mutex::new((active, signer)),
        })
    }

    pub fn signer(&self) -> Result<Arc<Signer>, Error> {
        let active = self.located.active_id()?;
        let mut current = self.current.lock().expect("DKIM store lock poisoned");
        let manifest = self.located.manifest(&active)?;
        if manifest.retired.is_some() {
            return Err("the selected DKIM key is retired".into());
        }
        if active != current.0 || manifest.fingerprint != current.1.fingerprint() {
            *current = (
                active.clone(),
                Arc::new(self.located.signer(&active, &manifest)?),
            );
        }
        Ok(Arc::clone(&current.1))
    }
}

/// The store directory bound to the configured sender and its domain.
pub struct Located {
    root: PathBuf,
    sender: String,
    domain: String,
}

impl Located {
    pub fn at(sender: &str, root: &Path) -> Result<Self, Error> {
        if crate::smtp::command::address(sender).as_deref() != Some(sender) {
            return Err("JUSTOBOX_OUTBOUND_SENDER must be a valid sender address".into());
        }
        Ok(Self {
            root: private_root(root)?,
            sender: sender.into(),
            domain: sender
                .split_once('@')
                .map_or(sender, |(_, domain)| domain)
                .into(),
        })
    }

    pub fn domain(&self) -> &str {
        &self.domain
    }

    fn lock(&self) -> Result<fs::File, Error> {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join("operator.lock"))?;
        file.lock()?;
        Ok(file)
    }

    fn active_id(&self) -> Result<String, Error> {
        let name = String::from_utf8(read(&self.root.join("active"), 64, true)?)?;
        if name.len() == 32 && id_bytes(&name) {
            Ok(name)
        } else {
            Err("no active DKIM key; activate a prepared selector first".into())
        }
    }

    fn optional_active_id(&self) -> Result<Option<String>, Error> {
        match fs::symlink_metadata(self.root.join("active")) {
            Ok(_) => self.active_id().map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn manifest(&self, id: &str) -> Result<Manifest, Error> {
        let bytes = read(
            &self.root.join(id).join("manifest.json"),
            MANIFEST_LIMIT,
            true,
        )?;
        let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|_| {
            "a DKIM generation manifest is unreadable; restore it or remove that generation directory"
        })?;
        if manifest.version != 1
            || manifest.fingerprint.len() != 64
            || !id_bytes(&manifest.fingerprint)
        {
            return Err("a DKIM generation manifest has an unsupported version".into());
        }
        if manifest.sender != self.sender || manifest.domain != self.domain {
            return Err(format!(
                "this key belongs to a different sender or domain ({})",
                manifest.domain
            )
            .into());
        }
        Ok(manifest)
    }

    fn find(&self, selector: &str) -> Result<(String, Manifest), Error> {
        self.generations()?
            .into_iter()
            .find(|(_, manifest)| manifest.selector == selector)
            .ok_or_else(|| format!("no key uses selector {selector}; create one first").into())
    }

    fn generations(&self) -> Result<Vec<(String, Manifest)>, Error> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let id = entry?.file_name().to_string_lossy().into_owned();
            if id.len() == 32 && id_bytes(&id) {
                if found.len() >= MAX_GENERATIONS {
                    return Err("the DKIM store holds too many generations".into());
                }
                found.push((id.clone(), self.manifest(&id)?));
            }
        }
        Ok(found)
    }

    fn signer(&self, id: &str, manifest: &Manifest) -> Result<Signer, Error> {
        if manifest.domain != self.domain {
            return Err(format!(
                "this key belongs to domain {}; it cannot be used for {}",
                manifest.domain, self.domain
            )
            .into());
        }
        if manifest.retired.is_some() {
            return Err("the selected DKIM key is retired".into());
        }
        let pem = read(&self.root.join(id).join("key.pem"), 16384, true)?;
        let signer = Signer::from_pem(&self.sender, &manifest.selector, &pem)?;
        if signer.fingerprint() != manifest.fingerprint {
            return Err("DKIM key does not match its stored fingerprint".into());
        }
        Ok(signer)
    }

    fn save(&self, id: &str, manifest: &Manifest) -> Result<(), Error> {
        let path = self.root.join(id);
        let pending = path.join("manifest.pending");
        clear_pending(&pending)?;
        write_new(&pending, &serde_json::to_vec(manifest)?)?;
        fs::rename(&pending, path.join("manifest.json"))?;
        sync_directory(&path)
    }

    fn entry(&self, id: &str, manifest: &Manifest, active: Option<&String>) -> Generation {
        let signer = (manifest.retired.is_none())
            .then(|| self.signer(id, manifest).ok())
            .flatten();
        Generation {
            record: signer.map(|signer| signer.dns_record()),
            state: manifest.state(Some(id) == active.map(String::as_str)),
            id: id.into(),
            selector: manifest.selector.clone(),
            fingerprint: manifest.fingerprint.clone(),
            resolvers: manifest.observations.len(),
        }
    }
}

fn id_bytes(id: &str) -> bool {
    id.bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Generation {
    pub id: String,
    pub selector: String,
    pub state: &'static str,
    pub fingerprint: String,
    pub resolvers: usize,
    /// The publishable DNS record; absent once the key is retired.
    pub record: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub domain: String,
    pub active_selector: Option<String>,
    /// The selector that was active before the latest activation.
    pub previous: Option<String>,
    pub generations: Vec<Generation>,
}

/// Creates a key for a new selector. Signing does not change until `activate`.
pub fn prepare(located: &Located, selector: &str) -> Result<Generation, Error> {
    Signer::validate_selector(selector)?;
    let _lock = located.lock()?;
    let existing = located.generations()?;
    if existing.len() >= MAX_GENERATIONS {
        return Err("the DKIM store holds the maximum number of generations".into());
    }
    if existing.iter().any(|(_, seen)| seen.selector == selector) {
        return Err(format!(
            "selector {selector} already has a key; choose a new selector, because reusing one replaces its published DNS record"
        )
        .into());
    }
    let pem = keygen::pem()?;
    let signer = Signer::from_pem(&located.sender, selector, &pem)?;
    let manifest = Manifest::new(selector, located, signer.fingerprint());
    let id = write_generation(&located.root, &manifest, &pem)?;
    Ok(located.entry(&id, &manifest, None))
}

/// Observes the published record through every resolver and records each match.
pub fn check(
    located: &Located,
    selector: &str,
    resolvers: &[SocketAddr],
) -> Result<Generation, Error> {
    let _lock = located.lock()?;
    observe(located, selector, resolvers)
}

fn observe(
    located: &Located,
    selector: &str,
    resolvers: &[SocketAddr],
) -> Result<Generation, Error> {
    let (id, mut manifest) = located.find(selector)?;
    let signer = located.signer(&id, &manifest)?;
    let mut failure = None;
    for server in resolvers {
        match verify(&signer, *server) {
            Err(reason) => failure = failure.or(Some(reason)),
            Ok(()) => manifest.observe(server.to_string()),
        }
    }
    located.save(&id, &manifest)?;
    if let Some(reason) = failure {
        return Err(reason.into());
    }
    Ok(located.entry(&id, &manifest, None))
}

/// Activates a prepared selector after rechecking it through every resolver.
pub fn activate(
    located: &Located,
    selector: &str,
    resolvers: &[SocketAddr],
) -> Result<Status, Error> {
    let _lock = located.lock()?;
    let (id, manifest) = located.find(selector)?;
    if manifest.retired.is_some() {
        return Err(
            format!("selector {selector} is retired; create a new selector instead").into(),
        );
    }
    let distinct = resolvers
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    if distinct < REQUIRED_RESOLVERS {
        return Err(format!(
            "selector {selector} was confirmed by {} resolver; check it through {REQUIRED_RESOLVERS} independent resolvers before activating",
            distinct
        )
        .into());
    }
    observe(located, selector, resolvers)?;
    let previous = located
        .optional_active_id()?
        .filter(|previous| previous != &id);
    if let Some(previous) = &previous {
        let mut outgoing = located.manifest(previous)?;
        // The atomic pointer supplies the current activation time. Save it before replacing the pointer.
        let activated = fs::metadata(located.root.join("active"))?.modified()?;
        outgoing.last_activation = Some(activated.duration_since(UNIX_EPOCH)?.as_secs());
        located.save(previous, &outgoing)?;
    }
    point_to(located, &id)?;
    let mut status = status(located)?;
    status.previous = previous.filter(|previous| {
        status
            .generations
            .iter()
            .any(|generation| &generation.id == previous)
    });
    Ok(status)
}

fn clear_pending(path: &Path) -> Result<(), Error> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn point_to(located: &Located, id: &str) -> Result<(), Error> {
    let pending = located.root.join("pending-active");
    clear_pending(&pending)?;
    write_new(&pending, id.as_bytes())?;
    sync_directory(&located.root)?;
    fs::rename(&pending, located.root.join("active"))?;
    sync_directory(&located.root)
}

/// Retires a generation locally. Its key file and DNS record are kept.
pub fn retire(located: &Located, selector: &str) -> Result<(), Error> {
    let _lock = located.lock()?;
    let (id, mut manifest) = located.find(selector)?;
    if located.optional_active_id()?.as_ref() == Some(&id) {
        return Err(format!(
            "selector {selector} is active; activate another selector before retiring it. For a suspected compromise, remove its DNS record, create a new selector and activate it"
        )
        .into());
    }
    if manifest.retired.is_some() {
        return Err(format!("selector {selector} is already retired").into());
    }
    manifest.retired = Some(now());
    located.save(&id, &manifest)
}

pub fn status(located: &Located) -> Result<Status, Error> {
    let active = located.active_id().ok();
    let generations: Vec<Generation> = located
        .generations()?
        .iter()
        .map(|(id, manifest)| located.entry(id, manifest, active.as_ref()))
        .collect();
    let active_selector = active
        .as_ref()
        .and_then(|active| {
            generations
                .iter()
                .find(|generation| &generation.id == active)
        })
        .map(|generation| generation.selector.clone());
    Ok(Status {
        domain: located.domain.clone(),
        active_selector,
        previous: None,
        generations,
    })
}

fn write_generation(root: &Path, manifest: &Manifest, pem: &[u8]) -> Result<String, Error> {
    let id = generation_id()?;
    let pending = root.join(format!("pending-{id}"));
    fs::create_dir(&pending)?;
    let result = publish(root, &pending, &id, &serde_json::to_vec(manifest)?, pem);
    if result.is_err() {
        let _ = fs::remove_dir_all(&pending);
    }
    result?;
    Ok(id)
}

fn publish(
    root: &Path,
    pending: &Path,
    id: &str,
    manifest: &[u8],
    pem: &[u8],
) -> Result<(), Error> {
    write_new(&pending.join("key.pem"), pem)?;
    write_new(&pending.join("manifest.json"), manifest)?;
    sync_directory(pending)?;
    fs::rename(pending, root.join(id))?;
    sync_directory(root)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
