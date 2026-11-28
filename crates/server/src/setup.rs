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
    if !origin.allows_setup() {
        eprintln!("First-run setup requires HTTPS or a loopback browser origin.");
        return Ok(());
    }
    let token = browser_auth::random_token()?;
    if repository::issue_link(db, &token)? {
        println!("Create the first Justobox administrator (link expires in 30 minutes)\n{}/setup#{token}", origin.as_str());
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
    if !create_admin(&token, &email, password.as_bytes()).map_err(|_| Unavailable)? {
        return Err(InvalidLink);
    }
    Ok(RegisteredAccount { username: email })
}

fn create_admin(token: &str, email: &str, password: &[u8]) -> Result<bool, crate::Error> {
    let mut db = repository::connect()?;
    if !repository::link_is_valid(&mut db, token)? {
        return Ok(false);
    }
    let hash = browser_auth::hash_password(password)?;
    repository::redeem_link(&mut db, token, email, &hash)
}
