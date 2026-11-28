//! Private listener observations. Never expose these through public health endpoints.
use super::{read, write_new, Generation};
use crate::mailbox::Error;
use rustls::pki_types::UnixTime;
use serde_json::{json, Value};
use std::{env, fs, path::Path, sync::Mutex};

const WARNING_SECONDS: u64 = 30 * 24 * 60 * 60;
const FRESH_SECONDS: u64 = 5;

pub(super) struct Snapshot(Value);

impl Snapshot {
    pub(super) fn new(active: &str, current: &Mutex<Generation>) -> Result<Self, Error> {
        let mut snapshot = Self(json!({"generation": ""}));
        snapshot.update(active, current, false)?;
        Ok(snapshot)
    }

    pub(super) fn update(
        &mut self,
        active: &str,
        current: &Mutex<Generation>,
        rejected: bool,
    ) -> Result<(), Error> {
        let now = UnixTime::now().as_secs();
        if self.0["generation"] != active {
            self.0["expires_at"] = current
                .lock()
                .expect("certificate lock poisoned")
                .expires_at()?
                .into();
            self.0["generation"] = active.into();
            self.0["last_successful_reload"] = now.into();
        }
        self.0["checked_at"] = now.into();
        self.0["tls_valid"] = current
            .lock()
            .expect("certificate lock poisoned")
            .is_valid()
            .into();
        self.0["reload_error"] = if rejected {
            json!("reload-rejected")
        } else {
            Value::Null
        };
        Ok(())
    }

    pub(super) fn write(&self, root: &Path) -> Result<(), Error> {
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|_| "status randomness unavailable")?;
        let pending = root.join(format!("status-{:016x}", u64::from_ne_bytes(random)));
        let result = (|| {
            write_new(&pending, &serde_json::to_vec(&self.0)?)?;
            fs::rename(&pending, root.join("status.json"))?;
            Ok(())
        })();
        let _ = fs::remove_file(pending);
        result
    }
}

pub fn report() -> Result<(), Error> {
    let root = env::var_os("JUSTOBOX_TLS_GENERATIONS").ok_or("certificate store missing")?;
    // Reuse the store privacy check without requiring access to private key inputs.
    let root = super::private_root(Path::new(&root))?;
    let value: Value = serde_json::from_slice(&read(&root.join("status.json"), 1024, true)?)?;
    let mut output = sanitized(&value)?;
    let state = state(&output, UnixTime::now().as_secs());
    output["state"] = state.into();
    println!("{output}");
    if state == "ready" {
        Ok(())
    } else {
        Err("certificate needs operator attention".into())
    }
}

fn sanitized(value: &Value) -> Result<Value, Error> {
    let generation = value["generation"].as_str().ok_or("invalid status")?;
    if generation.len() != 32 || !generation.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid status".into());
    }
    let error = match value.get("reload_error") {
        Some(Value::Null) => Value::Null,
        Some(Value::String(error)) if error == "reload-rejected" => json!(error),
        _ => return Err("invalid status".into()),
    };
    let mut output = json!({"generation": generation, "reload_error": error});
    output["tls_valid"] = value["tls_valid"].as_bool().ok_or("invalid status")?.into();
    for field in ["expires_at", "checked_at", "last_successful_reload"] {
        output[field] = value[field]
            .as_u64()
            .ok_or("invalid status timestamp")?
            .into();
    }
    Ok(output)
}

fn state(value: &Value, now: u64) -> &'static str {
    let checked = value["checked_at"].as_u64().expect("validated timestamp");
    let expiry = value["expires_at"].as_u64().expect("validated timestamp");
    if checked > now || now - checked > FRESH_SECONDS {
        "stale"
    } else if expiry < now {
        "expired"
    } else if value["tls_valid"] == false {
        "invalid-certificate"
    } else if !value["reload_error"].is_null() {
        "reload-rejected"
    } else if expiry.saturating_sub(now) <= WARNING_SECONDS {
        "expiring"
    } else {
        "ready"
    }
}
