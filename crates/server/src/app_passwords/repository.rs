use super::Password;
use justobox_server::{auth::Identity, database, mailbox::Error};
use postgres::Transaction;

const MAX_MAIL_APP_PASSWORDS: i64 = 20;
const APP_PASSWORD_RECOVERY_SECONDS: i32 = 30;

fn scoped<T>(
    identity: &Identity,
    operation: impl FnOnce(&mut Transaction<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut client = database::connect(database::Role::Runtime, database::Application::Auth)?;
    let mut tx = client.transaction()?;
    tx.query_one(
        "SELECT set_config('justobox.tenant_id',$1,true), set_config('justobox.account_id',$2,true)",
        &[&identity.tenant.to_string(), &identity.account.to_string()],
    )?;
    let result = operation(&mut tx)?;
    tx.commit()?;
    Ok(result)
}

pub(super) fn list(identity: &Identity) -> Result<Vec<Password>, Error> {
    scoped(identity, |tx| {
        Ok(tx.query(
            "SELECT id, name FROM justobox.mail_app_passwords WHERE deleted_at IS NULL ORDER BY id",
            &[],
        )?.into_iter().map(|row| Password { id: row.get::<_, i64>(0).to_string(), name: row.get(1) }).collect())
    })
}

pub(super) fn create(identity: &Identity, name: &str, hash: &[u8]) -> Result<Option<i64>, Error> {
    scoped(identity, |tx| {
        let lock = format!(
            "mail-app-passwords:{}:{}",
            identity.tenant, identity.account
        );
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            &[&lock],
        )?;
        tx.execute(
            "DELETE FROM justobox.mail_app_passwords
             WHERE deleted_at <= clock_timestamp() - make_interval(secs => $1::integer)",
            &[&APP_PASSWORD_RECOVERY_SECONDS],
        )?;
        let row = tx.query_opt(
            "INSERT INTO justobox.mail_app_passwords(tenant_id, account_id, name, secret_hash)
             SELECT $1,$2,$3,$4 WHERE
               (SELECT count(*) FROM justobox.mail_app_passwords) < $5
             RETURNING id",
            &[
                &identity.tenant,
                &identity.account,
                &name,
                &hash,
                &MAX_MAIL_APP_PASSWORDS,
            ],
        )?;
        Ok(row.map(|row| row.get(0)))
    })
}

pub(super) fn revoke(identity: &Identity, id: i64) -> Result<Option<i64>, Error> {
    scoped(identity, |tx| {
        let row = tx.query_opt(
            "UPDATE justobox.mail_app_passwords
             SET deleted_at=clock_timestamp(), revoke_revision=revoke_revision+1
             WHERE id=$1 AND deleted_at IS NULL RETURNING revoke_revision",
            &[&id],
        )?;
        Ok(row.map(|row| row.get(0)))
    })
}

pub(super) fn restore(identity: &Identity, id: i64, revision: i64) -> Result<bool, Error> {
    scoped(identity, |tx| {
        let changed = tx.execute(
            "UPDATE justobox.mail_app_passwords SET deleted_at=NULL
             WHERE id=$1 AND revoke_revision=$2
               AND deleted_at > clock_timestamp() - make_interval(secs => $3::integer)",
            &[&id, &revision, &APP_PASSWORD_RECOVERY_SECONDS],
        )?;
        Ok(changed == 1)
    })
}
