use justobox_server::{browser_auth, configuration::Origin, smtp::normalize_address};
use postgres::Client;
use serde::{Deserialize, Serialize};

mod repository;

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum Registration {
    Account {
        token: String,
        email: String,
        password: String,
    },
}

#[derive(Serialize)]
pub(crate) struct RegisteredAccount {
    username: String,
    outcome: SetupOutcome,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum SetupOutcome {
    Created,
    PasswordReset,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(crate) enum DnsRequest {
    Domain { domain: String },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DnsRecords {
    domain: String,
    mail_host: String,
    dkim_owner: String,
    dmarc_owner: String,
}

pub(crate) fn dns_records(request: DnsRequest) -> Option<DnsRecords> {
    let DnsRequest::Domain { domain } = request;
    let domain = domain.trim();
    let domain = domain.strip_suffix('.').unwrap_or(domain);
    let (_, last_label) = domain.rsplit_once('.')?;
    // Allow room for at least a one-character selector and the DKIM prefix.
    if domain.len() > 240 || !last_label.bytes().any(|byte| byte.is_ascii_alphabetic()) {
        return None;
    }
    let address = normalize_address(&format!("x@{domain}"))?;
    let (_, domain) = address.split_once('@')?;
    Some(DnsRecords {
        domain: domain.into(),
        mail_host: format!("mail.{domain}"),
        dkim_owner: format!("<selector>._domainkey.{domain}"),
        dmarc_owner: format!("_dmarc.{domain}"),
    })
}

pub fn announce(db: &mut Client) -> Result<(), crate::Error> {
    let origin = Origin::load()?;
    match repository::setup_state(db)? {
        repository::SetupState::Closed {
            administrators: Some(administrators),
        } => {
            // Email addresses only; password material never leaves the database.
            println!("First-run setup is closed; instance administrator: {administrators}.");
            let command = if std::env::var("JUSTOBOX_DEPLOYMENT").as_deref() == Ok("compose") {
                "docker compose run --rm --no-deps migrate setup-link --reset"
            } else {
                "justobox-server setup-link --reset"
            };
            println!("Forgot the administrator password? Run '{command}' to issue a reset link.");
        }
        repository::SetupState::Closed { administrators: None } => {
            println!("First-run setup is closed; no instance administrator with a password identity is configured.");
            println!("Recover access by replacing the password hash as documented in docs/browser-inbox.md.");
        }
        repository::SetupState::Open => {
            if !origin.allows_setup() {
                eprintln!("First-run setup requires HTTPS or a loopback browser origin.");
                return Ok(());
            }
            let token = browser_auth::random_token()?;
            if repository::issue_link(db, &token)? {
                println!("Create the first Justobox administrator (link expires in 30 minutes)\n{}/setup#{token}", origin.as_str());
            }
        }
    }
    Ok(())
}

pub fn announce_reset(db: &mut Client) -> Result<(), crate::Error> {
    let origin = Origin::load()?;
    match repository::setup_state(db)? {
        repository::SetupState::Closed {
            administrators: Some(administrators),
        } => {
            if !origin.allows_setup() {
                eprintln!("Administrator password reset requires HTTPS or a loopback browser origin.");
                return Ok(());
            }
            let token = browser_auth::random_token()?;
            repository::issue_reset_link(db, &token)?;
            println!("Reset the password for the instance administrator: {administrators}");
            println!("Open the link and submit the administrator email with a new password (expires in 30 minutes):");
            println!("{}/setup#{token}", origin.as_str());
        }
        repository::SetupState::Closed { administrators: None } => {
            println!("No instance administrator with a password identity is configured; there is nothing to reset.");
        }
        repository::SetupState::Open => {
            println!("No account exists yet; run 'setup-link' to create the first administrator.");
        }
    }
    Ok(())
}

pub(crate) enum RegistrationFailure {
    InvalidCredentials,
    InvalidLink,
    Unavailable,
}

pub(crate) fn register(body: Registration) -> Result<RegisteredAccount, RegistrationFailure> {
    use RegistrationFailure::{InvalidCredentials, InvalidLink, Unavailable};
    let Registration::Account {
        token,
        email,
        password,
    } = body;
    let email = normalize_address(&email).ok_or(InvalidCredentials)?;
    if token.len() != 64
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || !(12..=1024).contains(&password.len())
    {
        return Err(InvalidCredentials);
    }
    let mut db = repository::connect().map_err(|_| Unavailable)?;
    if repository::link_is_reset(&mut db, &token).map_err(|_| Unavailable)? {
        let hash = browser_auth::hash_password(password.as_bytes()).map_err(|_| Unavailable)?;
        return repository::redeem_reset(&mut db, &token, &email, &hash)
            .map_err(|_| Unavailable)?
            .then_some(RegisteredAccount {
                username: email,
                outcome: SetupOutcome::PasswordReset,
            })
            .ok_or(InvalidLink);
    }
    if !create_admin(&mut db, &token, &email, password.as_bytes()).map_err(|_| Unavailable)? {
        return Err(InvalidLink);
    }
    Ok(RegisteredAccount {
        username: email,
        outcome: SetupOutcome::Created,
    })
}

fn create_admin(db: &mut Client, token: &str, email: &str, password: &[u8]) -> Result<bool, crate::Error> {
    if !repository::link_is_valid(db, token)? {
        return Ok(false);
    }
    let hash = browser_auth::hash_password(password)?;
    repository::redeem_link(db, token, email, &hash)
}
