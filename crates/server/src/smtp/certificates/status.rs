//! Private listener observations. Never expose these through public health endpoints.
use super::{read, write_new, Generation};
use crate::{
    configuration::CertificateStore,
    mailbox::Error,
    payload::{validate_json, Object},
};
use rustls::pki_types::UnixTime;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, sync::Mutex};

const WARNING_SECONDS: u64 = 30 * 24 * 60 * 60;
const FRESH_SECONDS: u64 = 5;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ReloadError {
    ReloadRejected,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ReloadObservation {
    Error(ReloadError),
    Clear(()),
}

#[derive(Serialize, Deserialize)]
pub(super) struct Snapshot {
    generation: String,
    expires_at: u64,
    last_successful_reload: u64,
    checked_at: u64,
    tls_valid: bool,
    reload_error: ReloadObservation,
}

impl Snapshot {
    pub(super) fn new(active: &str, current: &Mutex<Generation>) -> Result<Self, Error> {
        let now = UnixTime::now().as_secs();
        let mut current = current.lock().expect("certificate lock poisoned");
        Ok(Self {
            generation: active.into(),
            expires_at: current.expires_at()?,
            last_successful_reload: now,
            checked_at: now,
            tls_valid: current.is_valid(),
            reload_error: ReloadObservation::Clear(()),
        })
    }

    pub(super) fn update(
        &mut self,
        active: &str,
        current: &Mutex<Generation>,
        rejected: bool,
    ) -> Result<(), Error> {
        let now = UnixTime::now().as_secs();
        let mut current = current.lock().expect("certificate lock poisoned");
        if self.generation != active {
            self.expires_at = current.expires_at()?;
            self.generation = active.into();
            self.last_successful_reload = now;
        }
        self.checked_at = now;
        self.tls_valid = current.is_valid();
        self.reload_error = if rejected {
            ReloadObservation::Error(ReloadError::ReloadRejected)
        } else {
            ReloadObservation::Clear(())
        };
        Ok(())
    }

    pub(super) fn write(&self, root: &Path) -> Result<(), Error> {
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|_| "status randomness unavailable")?;
        let pending = root.join(format!("status-{:016x}", u64::from_ne_bytes(random)));
        let result = (|| {
            write_new(&pending, &serde_json::to_vec(self)?)?;
            fs::rename(&pending, root.join("status.json"))?;
            Ok(())
        })();
        let _ = fs::remove_file(pending);
        result
    }
}

#[derive(Serialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum State {
    Stale,
    Expired,
    InvalidCertificate,
    ReloadRejected,
    Expiring,
    Ready,
}

#[derive(Serialize)]
struct Report {
    #[serde(flatten)]
    snapshot: Snapshot,
    state: State,
}

pub fn report() -> Result<(), Error> {
    let root = CertificateStore::root()?;
    // Reuse the store privacy check without requiring access to private key inputs.
    let root = super::private_root(&root)?;
    let bytes = read(&root.join("status.json"), 1024, true)?;
    validate_json(&bytes).map_err(|_| "invalid status")?;
    let Object(snapshot): Object<Snapshot> =
        serde_json::from_slice(&bytes).map_err(|_| "invalid status")?;
    if snapshot.generation.len() != 32
        || !snapshot.generation.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("invalid status".into());
    }
    let state = state(&snapshot, UnixTime::now().as_secs());
    let ready = state == State::Ready;
    println!("{}", serde_json::to_string(&Report { snapshot, state })?);
    if ready {
        Ok(())
    } else {
        Err("certificate needs operator attention".into())
    }
}

fn state(snapshot: &Snapshot, now: u64) -> State {
    if snapshot.checked_at > now || now - snapshot.checked_at > FRESH_SECONDS {
        State::Stale
    } else if snapshot.expires_at < now {
        State::Expired
    } else if !snapshot.tls_valid {
        State::InvalidCertificate
    } else if matches!(snapshot.reload_error, ReloadObservation::Error(_)) {
        State::ReloadRejected
    } else if snapshot.expires_at.saturating_sub(now) <= WARNING_SECONDS {
        State::Expiring
    } else {
        State::Ready
    }
}
