//! Password verification produces a verified identity before session issuance.
//! Future SSO and MFA checks must complete at that boundary, never as inbox sessions.
use crate::{auth::Identity, database, mailbox::Error};
use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use std::sync::OnceLock;

mod repository;

pub enum LoginFailure {
    Invalid,
    Throttled,
    Unavailable,
}

pub fn random_token() -> Result<String, Error> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| "randomness unavailable")?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn hash_password(password: &[u8]) -> Result<String, Error> {
    if !(12..=1024).contains(&password.len()) {
        return Err("invalid password length".into());
    }
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|_| "randomness unavailable")?;
    let salt = SaltString::encode_b64(&salt).map_err(|_| "invalid salt")?;
    Argon2::default()
        .hash_password(password, &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| "password hashing failed".into())
}

fn verify(hash: &str, password: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    // Only the provisioning profile is supported; database values cannot raise resource costs.
    if parsed.algorithm.as_str() != "argon2id"
        || parsed.version != Some(19)
        || parsed.params.get_decimal("m") != Some(19456)
        || parsed.params.get_decimal("t") != Some(2)
        || parsed.params.get_decimal("p") != Some(1)
    {
        return false;
    }
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

struct VerifiedLogin {
    id: i64,
    version: i64,
    hash: String,
}

fn check_password(
    username: &str,
    password: &str,
    agent: &str,
    ip: &str,
) -> Result<VerifiedLogin, LoginFailure> {
    let mut db = database::connect(database::Role::Runtime, database::Application::Login)
        .map_err(|_| LoginFailure::Unavailable)?;
    let row = db
        .query_one("SELECT * FROM justobox.login_lookup($1)", &[&username])
        .map_err(|_| LoginFailure::Unavailable)?;
    if !row.get::<_, bool>(0) {
        return Err(LoginFailure::Throttled);
    }
    let id: Option<i64> = row.get(1);
    let hash: Option<String> = row.get(3);
    static DUMMY: OnceLock<String> = OnceLock::new();
    if DUMMY.get().is_none() {
        // Random dummy material equalizes unknown-identity verification cost
        // without embedding a fixed password in the binary.
        let dummy = random_token().map_err(|_| LoginFailure::Unavailable)?;
        let hash = hash_password(dummy.as_bytes()).map_err(|_| LoginFailure::Unavailable)?;
        let _ = DUMMY.set(hash);
    }
    let dummy = DUMMY.get().ok_or(LoginFailure::Unavailable)?;
    let valid = verify(hash.as_deref().unwrap_or(dummy), password);
    if let (true, Some(id), Some(hash)) = (valid, id, hash) {
        return Ok(VerifiedLogin {
            id,
            version: row.get(2),
            hash,
        });
    }
    db.query_one(
        "SELECT justobox.record_auth_event($1,'login_failure',$2,$3)",
        &[&id, &agent, &ip],
    )
    .map_err(|_| LoginFailure::Unavailable)?;
    Err(LoginFailure::Invalid)
}

fn issue_session(
    login: VerifiedLogin,
    key: &str,
    agent: &str,
    ip: &str,
) -> Result<String, LoginFailure> {
    let token = random_token().map_err(|_| LoginFailure::Unavailable)?;
    let mut db = database::connect(database::Role::Runtime, database::Application::Session)
        .map_err(|_| LoginFailure::Unavailable)?;
    let row = db
        .query_one(
            "SELECT justobox.issue_session($1,$2,$3,$4,$5,$6,$7)",
            &[
                &login.id,
                &login.version,
                &login.hash,
                &token,
                &agent,
                &ip,
                &key,
            ],
        )
        .map_err(|_| LoginFailure::Unavailable)?;
    if !row.get::<_, bool>(0) {
        return Err(LoginFailure::Invalid);
    }
    Ok(token)
}

pub fn login(
    username: &str,
    password: &str,
    key: &str,
    agent: &str,
    ip: &str,
) -> Result<String, LoginFailure> {
    // SSO establishes its own verified identity; MFA must finish before calling issuance.
    issue_session(
        check_password(username, password, agent, ip)?,
        key,
        agent,
        ip,
    )
}

pub fn authenticate(token: &str) -> Result<Option<Identity>, Error> {
    let mut db = database::connect(database::Role::Runtime, database::Application::BrowserAuth)?;
    Ok(db
        .query_opt(
            "SELECT tenant_id,account_id FROM justobox.session_identity($1)",
            &[&token],
        )?
        .map(|row| Identity {
            tenant: row.get(0),
            account: row.get(1),
        }))
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum SecurityState {
    Sessions { sessions: Vec<DeviceSession> },
    Events { events: Vec<AuthEvent> },
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSession {
    id: String,
    current: bool,
    method: String,
    browser: String,
    ip: String,
    created_at: String,
    last_seen: String,
    expires_at: String,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthEvent {
    event: String,
    occurred_at: String,
    browser: String,
    ip: String,
    method: Option<String>,
}

pub fn security_state(token: &str, events: bool) -> Result<SecurityState, Error> {
    if events {
        Ok(SecurityState::Events {
            events: repository::auth_events(token)?,
        })
    } else {
        Ok(SecurityState::Sessions {
            sessions: repository::device_sessions(token)?,
        })
    }
}

pub fn revoke(
    token: &str,
    target: Option<i64>,
    logout: bool,
    agent: &str,
    ip: &str,
) -> Result<bool, Error> {
    let kind = if logout { "logout" } else { "session_revoked" };
    let mut db = database::connect(
        database::Role::Runtime,
        database::Application::RevokeSession,
    )?;
    Ok(db
        .query_one(
            "SELECT justobox.revoke_session($1,$2,$3,$4,$5)",
            &[&token, &target, &kind, &agent, &ip],
        )?
        .get(0))
}
