//! Operator-issued random bearer credentials. No user-supplied account scope is trusted.

use crate::{database, mailbox::Error};

pub struct Identity {
    pub tenant: i64,
    pub account: i64,
}

pub fn bearer(header: Option<&str>) -> Option<&str> {
    let (scheme, token) = header?.split_once(' ')?;
    (scheme.eq_ignore_ascii_case("Bearer")
        && token.len() == 64
        && token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
    .then_some(token)
}

pub fn authenticate(token: &str) -> Result<Option<Identity>, Error> {
    let mut client = database::connect(database::Role::Runtime, database::Application::Auth)?;
    let row = client.query_opt(
        "SELECT tenant_id, account_id FROM justobox.authenticate($1)",
        &[&token],
    )?;
    Ok(row.map(|row| Identity {
        tenant: row.get(0),
        account: row.get(1),
    }))
}

pub fn account_email(identity: &Identity) -> Result<Option<String>, Error> {
    let mut client = database::connect(database::Role::Runtime, database::Application::Auth)?;
    let row = client.query_opt(
        "SELECT address FROM justobox.accounts WHERE tenant_id = $1 AND account_id = $2 AND active",
        &[&identity.tenant, &identity.account],
    )?;
    Ok(row.map(|row| row.get(0)))
}
