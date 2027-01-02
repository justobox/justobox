use super::{
    UploadError, MAX_STAGED_BYTES, MAX_STAGED_FILES, UPLOAD_CLEANUP_GRACE_SECONDS,
    UPLOAD_LIFETIME_SECONDS,
};
use crate::{
    database::{self, Application, Role},
    mailbox::Mailbox,
};
use postgres::{Row, Transaction};

const UPLOAD_PURGE_BATCH_SIZE: i64 = 20;
const ARCHIVE_RETRY_SECONDS: f64 = 120.0;
const UPLOAD_CLEANUP_RETRY_SECONDS: f64 = 120.0;

pub(super) struct Reservation {
    pub tenant: i64,
    pub account: i64,
    pub finalized: bool,
    pub object_token: String,
}

#[derive(Clone, Copy)]
pub(super) struct Owner {
    pub tenant: i64,
    pub account: i64,
}

pub(super) struct PendingMessage {
    pub id: i64,
    pub raw: Vec<u8>,
}

pub(super) fn pending_messages(
    owner: Owner,
    limit: i64,
) -> Result<Vec<PendingMessage>, UploadError> {
    let mut db = connection()?;
    let mut tx = db.transaction()?;
    scope(&mut tx, owner)?;
    let messages = tx.query(
        "WITH candidates AS MATERIALIZED (
            SELECT id FROM justobox.messages WHERE archive_pending
            AND (archive_retry_at IS NULL OR archive_retry_at <= statement_timestamp())
            ORDER BY id LIMIT $1 FOR UPDATE SKIP LOCKED
         )
         UPDATE justobox.messages m
         SET archive_retry_at = statement_timestamp() + make_interval(secs => $2)
         FROM candidates c WHERE m.id = c.id RETURNING m.id, m.raw_message",
        &[&limit, &ARCHIVE_RETRY_SECONDS],
    )?;
    tx.commit()?;
    Ok(messages
        .into_iter()
        .map(|row| PendingMessage {
            id: row.get(0),
            raw: row.get(1),
        })
        .collect())
}

pub(super) fn mark_archived(
    mailbox: Mailbox,
    id: i64,
    size: i32,
    digest: &[u8],
) -> Result<(), UploadError> {
    let mut db = connection()?;
    let mut tx = db.transaction()?;
    scope(
        &mut tx,
        Owner {
            tenant: mailbox.tenant,
            account: mailbox.account,
        },
    )?;
    tx.execute(
        "UPDATE justobox.messages SET raw_message = NULL, object_size = $2, object_digest = $3,
            archive_pending = false, archive_retry_at = NULL
         WHERE id = $1 AND archive_pending",
        &[&id, &size, &digest],
    )?;
    tx.commit()?;
    Ok(())
}

#[derive(PartialEq, Eq)]
pub(crate) struct Reference {
    pub id: String,
    pub filename: String,
    pub size: u64,
    pub digest: Vec<u8>,
    pub object_token: String,
}

pub(crate) fn references(
    tx: &mut Transaction<'_>,
    ids: &[String],
) -> Result<Vec<Reference>, postgres::Error> {
    Ok(tx
        .query(
            "SELECT a.id, a.filename, a.size_bytes, a.digest, a.object_token
         FROM unnest($1::text[]) WITH ORDINALITY AS requested(id, ordinal)
         JOIN justobox.attachment_uploads a ON a.id = requested.id
         WHERE a.finalized AND NOT a.deleting AND a.expires_at > statement_timestamp()
         ORDER BY requested.ordinal FOR UPDATE OF a",
            &[&ids],
        )?
        .into_iter()
        .map(|row| Reference {
            id: row.get(0),
            filename: row.get(1),
            size: row.get::<_, i64>(2) as u64,
            digest: row.get(3),
            object_token: row.get(4),
        })
        .collect())
}

pub(crate) fn pin(
    tx: &mut Transaction<'_>,
    send_id: i64,
    ids: &[String],
) -> Result<(), postgres::Error> {
    // Update the same row the cleaner locks, so a concurrent expiry claim
    // observes the pin even if its statement snapshot predates the new link.
    tx.execute(
        "UPDATE justobox.attachment_uploads
         SET retained_until = greatest(retained_until, statement_timestamp() +
            make_interval(days => (SELECT sent_retention_days FROM justobox.outbound_policy)))
         WHERE id = ANY($1)",
        &[&ids],
    )?;
    tx.execute(
        "INSERT INTO justobox.sent_attachment_refs (tenant_id, account_id, send_id, position, upload_id)
         SELECT a.tenant_id, a.account_id, $1, selected.position, a.id
         FROM unnest($2::text[]) WITH ORDINALITY AS selected(id, position)
         JOIN justobox.attachment_uploads a ON a.id = selected.id",
        &[&send_id, &ids],
    )?;
    Ok(())
}

pub(crate) fn discard(tx: &mut Transaction<'_>, ids: &[String]) -> Result<(), postgres::Error> {
    tx.execute(
        "UPDATE justobox.attachment_uploads SET expires_at = least(expires_at, statement_timestamp())
         WHERE id = ANY($1) AND NOT deleting",
        &[&ids],
    )?;
    Ok(())
}

pub(super) fn reserve(
    session: &str,
    id: &str,
    filename: &str,
    size: usize,
    digest: &[u8],
    object_token: String,
) -> Result<Reservation, UploadError> {
    let mut db = connection()?;
    let mut tx = db.transaction()?;
    let mut owner = lock_owner(&mut tx, session)?;
    let size = size as i64;
    if let Some(row) = existing(&mut tx, id)? {
        if row.get::<_, String>(0) != filename
            || row.get::<_, i64>(1) != size
            || row.get::<_, &[u8]>(2) != digest
            || row.get::<_, bool>(4)
        {
            return Err(UploadError::Conflict);
        }
        owner.finalized = row.get(3);
        owner.object_token = row.get(5);
    } else {
        owner.object_token = object_token;
        insert(&mut tx, &owner, id, filename, size, digest)?;
    }
    tx.commit()?;
    Ok(owner)
}

fn existing(tx: &mut Transaction<'_>, id: &str) -> Result<Option<Row>, postgres::Error> {
    tx.query_opt(
        "SELECT filename, size_bytes, digest, finalized, expires_at <= now(), object_token
         FROM justobox.attachment_uploads WHERE id = $1",
        &[&id],
    )
}

fn insert(
    tx: &mut Transaction<'_>,
    owner: &Reservation,
    id: &str,
    filename: &str,
    size: i64,
    digest: &[u8],
) -> Result<(), UploadError> {
    let inserted = tx.execute(
        "INSERT INTO justobox.attachment_uploads
         (tenant_id, account_id, id, filename, size_bytes, digest, expires_at, object_token)
         SELECT $1, $2, $3, $4, $5::bigint, $6, now() + make_interval(secs => $7), $10
         FROM justobox.attachment_uploads
         WHERE expires_at > statement_timestamp()
            OR (NOT EXISTS (SELECT 1 FROM justobox.sent_attachment_refs p WHERE p.upload_id = attachment_uploads.id))
         HAVING count(*) < $8::bigint AND coalesce(sum(size_bytes), 0) + $5::bigint <= $9::bigint",
        &[
            &owner.tenant,
            &owner.account,
            &id,
            &filename,
            &size,
            &digest,
            &f64::from(UPLOAD_LIFETIME_SECONDS),
            &MAX_STAGED_FILES,
            &MAX_STAGED_BYTES,
            &owner.object_token,
        ],
    )?;
    if inserted == 0 {
        return Err(UploadError::Quota);
    }
    Ok(())
}

pub(super) fn finalize(session: &str, id: &str, owner: &Reservation) -> Result<(), UploadError> {
    let mut db = connection()?;
    let mut tx = db.transaction()?;
    let caller = lock_owner(&mut tx, session)?;
    if (caller.tenant, caller.account) != (owner.tenant, owner.account) {
        return Err(UploadError::Unauthorized);
    }
    let updated = tx.execute(
        "UPDATE justobox.attachment_uploads SET finalized = true
         WHERE id = $1 AND object_token = $2 AND NOT deleting AND expires_at > statement_timestamp()",
        &[&id, &owner.object_token],
    )?;
    if updated != 1 {
        return Err(UploadError::Conflict);
    }
    tx.commit()?;
    Ok(())
}

fn connection() -> Result<postgres::Client, UploadError> {
    database::connect(Role::Runtime, Application::AttachmentUpload)
        .map_err(|_| UploadError::Unavailable)
}

pub(super) fn maintenance_accounts(
    after: (i64, i64),
    limit: i64,
) -> Result<Vec<Owner>, UploadError> {
    let mut db = connection()?;
    let rows = db.query(
        "SELECT tenant_id, account_id FROM justobox.attachment_maintenance_accounts($1,$2,$3,$4)",
        &[
            &after.0,
            &after.1,
            &limit,
            &f64::from(UPLOAD_CLEANUP_GRACE_SECONDS),
        ],
    )?;
    Ok(rows
        .into_iter()
        .map(|row| Owner {
            tenant: row.get(0),
            account: row.get(1),
        })
        .collect())
}

pub(super) fn expired(owner: Owner) -> Result<Vec<String>, UploadError> {
    let mut db = connection()?;
    let mut tx = db.transaction()?;
    scope(&mut tx, owner)?;
    crate::mail_submission::sent::purge_expired(&mut tx).map_err(|_| UploadError::Unavailable)?;
    let rows = tx.query(
        "WITH candidates AS MATERIALIZED (
            SELECT a.id FROM justobox.attachment_uploads a
            WHERE a.expires_at < statement_timestamp() - make_interval(secs => $1)
            AND (a.retained_until IS NULL OR a.retained_until < statement_timestamp())
            AND (a.cleanup_retry_at IS NULL OR a.cleanup_retry_at <= statement_timestamp())
            AND NOT EXISTS (SELECT 1 FROM justobox.sent_attachment_refs p WHERE p.upload_id = a.id)
            ORDER BY a.expires_at LIMIT $2 FOR UPDATE SKIP LOCKED
         )
         UPDATE justobox.attachment_uploads a SET deleting = true,
            cleanup_retry_at = statement_timestamp() + make_interval(secs => $3)
         FROM candidates c WHERE a.id = c.id RETURNING a.object_token",
        &[
            &f64::from(UPLOAD_CLEANUP_GRACE_SECONDS),
            &UPLOAD_PURGE_BATCH_SIZE,
            &UPLOAD_CLEANUP_RETRY_SECONDS,
        ],
    )?;
    tx.commit()?;
    Ok(rows.into_iter().map(|row| row.get(0)).collect())
}

pub(super) fn remove_expired(owner: Owner, tokens: &[&str]) -> Result<(), UploadError> {
    if tokens.is_empty() {
        return Ok(());
    }
    let mut db = connection()?;
    let mut tx = db.transaction()?;
    scope(&mut tx, owner)?;
    tx.execute(
        "DELETE FROM justobox.attachment_uploads WHERE object_token = ANY($1) AND deleting",
        &[&tokens],
    )?;
    tx.commit()?;
    Ok(())
}

fn lock_owner(tx: &mut Transaction<'_>, session: &str) -> Result<Reservation, UploadError> {
    tx.batch_execute("SET LOCAL synchronous_commit = on; SET LOCAL statement_timeout = '10s'; SET LOCAL lock_timeout = '5s'")?;
    let row = tx
        .query_opt(
            "SELECT tenant_id, account_id FROM justobox.lock_browser_sender($1)",
            &[&session],
        )?
        .ok_or(UploadError::Unauthorized)?;
    let (tenant, account): (i64, i64) = (row.get(0), row.get(1));
    scope(tx, Owner { tenant, account })?;
    Ok(Reservation {
        tenant,
        account,
        finalized: false,
        object_token: String::new(),
    })
}

fn scope(tx: &mut Transaction<'_>, owner: Owner) -> Result<(), UploadError> {
    tx.query_one(
        "SELECT set_config('justobox.tenant_id', $1, true), set_config('justobox.account_id', $2, true)",
        &[&owner.tenant.to_string(), &owner.account.to_string()],
    )?;
    Ok(())
}
