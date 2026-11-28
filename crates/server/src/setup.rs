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
}

pub fn announce(db: &mut Client) -> Result<(), crate::Error> {
    let origin = Origin::load()?;
    match repository::setup_state(db)? {
        repository::SetupState::Closed {
            administrators: Some(administrators),
        } => {
            // Email addresses only; password material never leaves the database.
            println!("First-run setup is closed; instance administrator: {administrators}.");
            println!(
                "Forgot the administrator password? Run 'setup-link --reset' to issue a reset link."
            );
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
            .then_some(RegisteredAccount { username: email })
            .ok_or(InvalidLink);
    }
    if !create_admin(&mut db, &token, &email, password.as_bytes()).map_err(|_| Unavailable)? {
        return Err(InvalidLink);
    }
    Ok(RegisteredAccount { username: email })
}

fn create_admin(db: &mut Client, token: &str, email: &str, password: &[u8]) -> Result<bool, crate::Error> {
    if !repository::link_is_valid(db, token)? {
        return Ok(false);
    }
    let hash = browser_auth::hash_password(password)?;
    repository::redeem_link(db, token, email, &hash)
}
