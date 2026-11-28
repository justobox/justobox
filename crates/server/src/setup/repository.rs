use justobox_server::database;
use postgres::{Client, GenericClient, Transaction};

pub(super) fn connect() -> Result<Client, crate::Error> {
    database::connect("justobox_runtime", "justobox-setup")
}

pub(super) fn issue_link(db: &mut Client, token: &str) -> Result<bool, crate::Error> {
    let mut transaction = db.transaction()?;
    lock_setup(&mut transaction)?;
    let changed = transaction.execute(
        "INSERT INTO justobox.first_run_setup AS setup (singleton, expires_at, token_hash)
         SELECT true, statement_timestamp() + interval '30 minutes', sha256(convert_to($1, 'UTF8'))
         WHERE NOT EXISTS (SELECT 1 FROM justobox.accounts)
           AND NOT EXISTS (SELECT 1 FROM justobox.first_run_claim)
         ON CONFLICT (singleton) DO UPDATE
             SET expires_at = excluded.expires_at, token_hash = excluded.token_hash
             WHERE setup.token_hash IS NOT NULL",
        &[&token],
    )?;
    transaction.commit()?;
    Ok(changed != 0)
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
