use justobox_server::database;
use postgres::{Client, GenericClient, Transaction};

const SETUP_LINK_EXPIRY_MINUTES: i32 = 30;

pub(super) fn connect() -> Result<Client, crate::Error> {
    database::connect(database::Role::Runtime, database::Application::Setup)
}

pub(super) fn issue_link(db: &mut Client, token: &str) -> Result<bool, crate::Error> {
    let mut transaction = db.transaction()?;
    lock_setup(&mut transaction)?;
    let changed = transaction.execute(
        "INSERT INTO justobox.first_run_setup AS setup (singleton, expires_at, token_hash, reset)
         SELECT true, statement_timestamp() + make_interval(mins => $2), sha256(convert_to($1, 'UTF8')), false
         WHERE NOT EXISTS (SELECT 1 FROM justobox.accounts)
           AND NOT EXISTS (SELECT 1 FROM justobox.first_run_claim)
         ON CONFLICT (singleton) DO UPDATE
             SET expires_at = excluded.expires_at, token_hash = excluded.token_hash, reset = false
             WHERE setup.token_hash IS NOT NULL",
        &[&token, &SETUP_LINK_EXPIRY_MINUTES],
    )?;
    transaction.commit()?;
    Ok(changed != 0)
}

pub(super) fn issue_reset_link(db: &mut Client, token: &str) -> Result<(), crate::Error> {
    let mut transaction = db.transaction()?;
    lock_setup(&mut transaction)?;
    // Forced issuance replaces any outstanding link, including on installations
    // whose first-run row was closed with a NULL token.
    transaction.execute(
        "INSERT INTO justobox.first_run_setup AS setup (singleton, expires_at, token_hash, reset)
         SELECT true, statement_timestamp() + make_interval(mins => $2), sha256(convert_to($1, 'UTF8')), true
         ON CONFLICT (singleton) DO UPDATE
             SET expires_at = excluded.expires_at,
                 token_hash = excluded.token_hash,
                 reset = excluded.reset",
        &[&token, &SETUP_LINK_EXPIRY_MINUTES],
    )?;
    transaction.commit()?;
    Ok(())
}

pub(super) enum SetupState {
    Open,
    Closed { administrators: Option<String> },
}

pub(super) fn setup_state(db: &mut Client) -> Result<SetupState, crate::Error> {
    let row = db.query_one(
        "SELECT EXISTS (SELECT 1 FROM justobox.accounts),
                (SELECT string_agg(subject, ', ' ORDER BY subject)
                 FROM justobox.auth_identities i
                 JOIN justobox.accounts a
                   ON a.tenant_id = i.tenant_id AND a.account_id = i.account_id
                 WHERE a.is_instance_admin AND i.method = 'password' AND i.enabled
                   AND EXISTS (
                       SELECT 1 FROM justobox.password_credentials p
                       WHERE p.identity_id = i.id
                   ))",
        &[],
    )?;
    if !row.get::<_, bool>(0) {
        return Ok(SetupState::Open);
    }
    Ok(SetupState::Closed {
        administrators: row.get(1),
    })
}

pub(super) fn link_is_reset(db: &mut Client, token: &str) -> Result<bool, crate::Error> {
    let row = db.query_opt(
        "SELECT reset FROM justobox.first_run_setup
         WHERE expires_at > statement_timestamp()
           AND token_hash = sha256(convert_to($1, 'UTF8'))",
        &[&token],
    )?;
    Ok(row.is_some_and(|row| row.get(0)))
}

pub(super) fn redeem_reset(
    db: &mut Client,
    token: &str,
    email: &str,
    password_hash: &str,
) -> Result<bool, crate::Error> {
    let mut transaction = db.transaction()?;
    lock_setup(&mut transaction)?;
    if !reset_link_is_live(&mut transaction, token)? || claim_exists(&mut transaction, token)? {
        return Ok(false);
    }
    transaction.query_one("SELECT set_config('justobox.setup_token', $1, true)", &[&token])?;
    transaction.query_one("SELECT set_config('justobox.setup_email', $1, true)", &[&email])?;
    if let Err(error) = transaction.execute(
        "INSERT INTO justobox.admin_reset_grant (claimed_by, token_hash)
         VALUES (pg_current_xact_id(),
                 sha256(convert_to(current_setting('justobox.setup_token', true), 'UTF8')))",
        &[],
    ) {
        if is_unique_violation(&error) {
            return Ok(false);
        }
        return Err(error.into());
    }
    let changed = transaction.execute(
        "UPDATE justobox.admin_credential SET password_hash = $1",
        &[&password_hash],
    )?;
    if changed != 1 {
        // A mistyped address must not consume the link; the drop rolls the
        // transaction (and its claim) back.
        return Ok(false);
    }
    transaction.commit()?;
    Ok(true)
}

fn reset_link_is_live(transaction: &mut Transaction<'_>, token: &str) -> Result<bool, crate::Error> {
    Ok(transaction
        .query_one(
            "SELECT EXISTS (
                 SELECT 1 FROM justobox.first_run_setup
                 WHERE reset AND expires_at > statement_timestamp()
                   AND token_hash = sha256(convert_to($1, 'UTF8'))
             )",
            &[&token],
        )?
        .get(0))
}

fn claim_exists(transaction: &mut Transaction<'_>, token: &str) -> Result<bool, crate::Error> {
    // NULL-safe: the redeeming transaction has no assigned identifier yet here.
    Ok(transaction
        .query_one(
            "SELECT EXISTS (
                 SELECT 1 FROM justobox.admin_reset_claim
                 WHERE token_hash = sha256(convert_to($1, 'UTF8'))
                   AND claimed_by IS DISTINCT FROM pg_current_xact_id_if_assigned()
             )",
            &[&token],
        )?
        .get(0))
}

fn is_unique_violation(error: &postgres::Error) -> bool {
    use postgres::error::SqlState;
    error.code() == Some(&SqlState::UNIQUE_VIOLATION)
}

pub(super) fn link_is_valid(
    db: &mut impl GenericClient,
    token: &str,
) -> Result<bool, crate::Error> {
    Ok(db
        .query_one(
            "SELECT EXISTS (
                 SELECT 1 FROM justobox.first_run_setup
                 WHERE expires_at > statement_timestamp()
                   AND token_hash = sha256(convert_to($1, 'UTF8'))
             ) AND NOT EXISTS (SELECT 1 FROM justobox.accounts)
               AND NOT EXISTS (SELECT 1 FROM justobox.first_run_claim)",
            &[&token],
        )?
        .get(0))
}

pub(super) fn redeem_link(
    db: &mut Client,
    token: &str,
    email: &str,
    password_hash: &str,
) -> Result<bool, crate::Error> {
    let mut transaction = db.transaction()?;
    lock_setup(&mut transaction)?;
    if !link_is_valid(&mut transaction, token)? {
        return Ok(false);
    }
    transaction.query_one(
        "SELECT set_config('justobox.setup_token', $1, true)",
        &[&token],
    )?;
    transaction.execute(
        "INSERT INTO justobox.setup_claim (claimed_by, singleton) VALUES (pg_current_xact_id(), true)",
        &[],
    )?;

    transaction.execute(
        "INSERT INTO justobox.setup_account (tenant_id, account_id, address, is_instance_admin)
         VALUES (1, 1, $1, true)",
        &[&email],
    )?;
    let identity: i64 = transaction
        .query_one(
            "INSERT INTO justobox.setup_identity (tenant_id, account_id, method, subject)
             VALUES (1, 1, 'password', $1) RETURNING id",
            &[&email],
        )?
        .get(0);
    transaction.execute(
        "INSERT INTO justobox.setup_credential (identity_id, password_hash) VALUES ($1, $2)",
        &[&identity, &password_hash],
    )?;
    transaction.commit()?;
    Ok(true)
}

fn lock_setup(transaction: &mut Transaction<'_>) -> Result<(), crate::Error> {
    // Private advisory lock namespace shared by setup link issuance and redemption.
    transaction.query_one("SELECT pg_advisory_xact_lock(783684, 1)", &[])?;
    Ok(())
}
