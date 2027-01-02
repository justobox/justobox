use super::{BrowserError, Composition, OutboundScope, Outcome, UndoWindow};
use crate::{attachments, database, mailbox::Error};
use postgres::Transaction;

const MAX_RETAINED_SEND_KEYS: i64 = 10_000;
const SEND_KEY_RETENTION_DAYS: i32 = 7;

pub(super) fn send(
    composition: &Composition,
    session: &str,
    key: &str,
    fingerprint: &[u8],
    outbound: &OutboundScope<'_>,
) -> Result<Outcome, BrowserError> {
    let files = if composition.attachment_ids.is_empty() {
        Vec::new()
    } else {
        match prepare_files(composition, session, key, fingerprint)? {
            Prepared::Replay(outcome) => return Ok(outcome),
            Prepared::Files(files) => files,
        }
    };
    accept(composition, session, key, fingerprint, outbound, &files)
}

enum Prepared {
    Replay(Outcome),
    Files(Vec<attachments::File>),
}

fn prepare_files(
    composition: &Composition,
    session: &str,
    key: &str,
    fingerprint: &[u8],
) -> Result<Prepared, BrowserError> {
    let mut db = database::connect(database::Role::Runtime, database::Application::BrowserSend)?;
    let mut tx = db.transaction()?;
    let sender = authorized_sender(&mut tx, composition, session)?;
    if let Some(mut outcome) = replay(&mut tx, key, fingerprint)? {
        finish_replay(tx, &mut outcome)?;
        return Ok(Prepared::Replay(outcome));
    }
    let references = attachments::references(&mut tx, &composition.attachment_ids)?;
    tx.commit()?;
    if references.len() != composition.attachment_ids.len() {
        return Err(BrowserError::AttachmentUnavailable);
    }
    attachments::load(sender.tenant, sender.account, references)
        .map(Prepared::Files)
        .map_err(|error| match error {
            attachments::UploadError::Invalid => BrowserError::MessageTooLarge,
            attachments::UploadError::Conflict => BrowserError::AttachmentUnavailable,
            _ => BrowserError::Unavailable,
        })
}

fn authorized_sender(
    tx: &mut Transaction<'_>,
    composition: &Composition,
    session: &str,
) -> Result<BrowserSender, BrowserError> {
    configure(tx)?;
    let sender = browser_sender(tx, session)?;
    if !composition.matches_account(sender.tenant, sender.account) {
        return Err(BrowserError::AccountChanged);
    }
    scope(tx, sender.tenant, sender.account)?;
    Ok(sender)
}

fn finish_replay(mut tx: Transaction<'_>, outcome: &mut Outcome) -> Result<(), BrowserError> {
    if let Some(id) = outcome.send_id.as_deref().and_then(|id| id.parse().ok()) {
        add_undo_window(&mut tx, id, outcome)?;
    }
    tx.commit()?;
    Ok(())
}

fn accept(
    composition: &Composition,
    session: &str,
    key: &str,
    fingerprint: &[u8],
    outbound: &OutboundScope<'_>,
    files: &[attachments::File],
) -> Result<Outcome, BrowserError> {
    let mut db = database::connect(database::Role::Runtime, database::Application::BrowserSend)?;
    let mut tx = db.transaction()?;
    let sender = authorized_sender(&mut tx, composition, session)?;
    if let Some(mut outcome) = replay(&mut tx, key, fingerprint)? {
        finish_replay(tx, &mut outcome)?;
        return Ok(outcome);
    }
    if !files.is_empty()
        && attachments::references(&mut tx, &composition.attachment_ids)?
            .iter()
            .ne(files.iter().map(|file| &file.reference))
    {
        return Err(BrowserError::AttachmentUnavailable);
    }
    super::sent::purge_expired(&mut tx)?;
    let retained = tx
        .query_one("SELECT count(*) FROM justobox.browser_send_keys", &[])?
        .get::<_, i64>(0);
    if retained >= MAX_RETAINED_SEND_KEYS {
        return Err(BrowserError::Unavailable);
    }
    let (mut outcome, send_id) =
        submit_composition(&mut tx, &sender, composition, outbound, files)?;
    tx.execute(
        "INSERT INTO justobox.browser_send_keys (tenant_id, account_id, key, fingerprint, local_count, queued_count, send_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
        &[&sender.tenant, &sender.account, &key, &fingerprint, &outcome.local, &outcome.queued, &send_id],
    )?;
    add_undo_window(&mut tx, send_id, &mut outcome)?;
    tx.commit()?;
    Ok(outcome)
}

fn add_undo_window(
    tx: &mut Transaction<'_>,
    id: i64,
    outcome: &mut Outcome,
) -> Result<(), postgres::Error> {
    // Browser timers take a signed 32-bit delay. The database still enforces the full deadline.
    if let Some(row) = tx.query_opt(
        "SELECT to_char(deadline AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"'),
         least(floor(extract(epoch FROM deadline - as_of) * 1000), $2::integer)::integer
         FROM justobox.sent_messages m JOIN justobox.outbound_queue q ON q.id = m.queue_id
         CROSS JOIN justobox.outbound_policy p
         CROSS JOIN LATERAL (SELECT q.created_at + make_interval(secs => p.undo_seconds) AS deadline) d
         CROSS JOIN (SELECT clock_timestamp() AS as_of) t
         WHERE m.id = $1 AND q.completed_at IS NULL AND deadline > as_of
         AND NOT EXISTS (SELECT 1 FROM justobox.browser_undo_requests u WHERE u.send_id = m.id)",
        &[&id, &i32::MAX],
    )? {
        outcome.undo = Some(UndoWindow {
            undo_until: row.get(0),
            undo_remaining_ms: row.get(1),
        });
    }
    Ok(())
}

pub(super) fn undo(
    session: &str,
    id: i64,
) -> Result<Option<Vec<super::sent::SentRecipient>>, BrowserError> {
    let mut db = database::connect(database::Role::Runtime, database::Application::BrowserUndo)?;
    let mut tx = db.transaction()?;
    configure(&mut tx)?;
    // Take the sender lock before the Undo statement takes its snapshot and deadline timestamp.
    let owner = browser_sender(&mut tx, session)?;
    scope(&mut tx, owner.tenant, owner.account)?;
    tx.query_one(
        "SELECT set_config('justobox.undo_session', $1, true)",
        &[&session],
    )?;
    record_undo(&mut tx, session, id, owner.tenant, owner.account)?;
    if tx
        .query_opt(
            "SELECT id FROM justobox.sent_messages
         WHERE id = $1 AND created_at >= now() - make_interval(days => (SELECT sent_retention_days FROM justobox.outbound_policy))",
            &[&id],
        )?
        .is_none()
    {
        return Ok(None);
    }
    let recipients = super::sent::recipients(&mut tx, id)?;
    tx.commit()?;
    Ok(Some(recipients))
}

fn record_undo(
    tx: &mut Transaction<'_>,
    session: &str,
    id: i64,
    tenant: i64,
    account: i64,
) -> Result<(), BrowserError> {
    let authorized: bool = tx
        .query_one(
            "WITH caller AS MATERIALIZED (
            SELECT tenant_id, account_id FROM justobox.lock_browser_sender($1)
            WHERE tenant_id = $3 AND account_id = $4
         ), recorded AS (
            INSERT INTO justobox.browser_undo_requests (tenant_id, account_id, send_id)
            SELECT i.tenant_id, i.account_id, m.id FROM caller i
            JOIN justobox.sent_messages m USING (tenant_id, account_id)
            JOIN justobox.outbound_queue q ON q.id = m.queue_id
            CROSS JOIN justobox.outbound_policy p
            WHERE m.id = $2 AND q.completed_at IS NULL
              AND statement_timestamp() < q.created_at + make_interval(secs => p.undo_seconds)
            ON CONFLICT DO NOTHING
         )
         SELECT EXISTS(SELECT 1 FROM caller)",
            &[&session, &id, &tenant, &account],
        )?
        .get(0);
    if !authorized {
        return Err(BrowserError::Unauthorized);
    }
    Ok(())
}

struct BrowserSender {
    tenant: i64,
    account: i64,
    address: String,
}

pub(super) fn session_readiness(
    session: &str,
    outbound: &OutboundScope<'_>,
) -> Result<super::Readiness, BrowserError> {
    let mut db = database::connect(
        database::Role::Runtime,
        database::Application::ComposeReadiness,
    )?;
    let mut tx = db.transaction()?;
    let row = tx
        .query_opt(
            "SELECT a.address, a.tenant_id, a.account_id FROM justobox.session_identity($1) i
             JOIN justobox.accounts a USING (tenant_id, account_id)
             WHERE a.active",
            &[&session],
        )?
        .ok_or(BrowserError::Unauthorized)?;
    let address =
        crate::smtp::normalize_address(row.try_get("address")?).ok_or(BrowserError::Unavailable)?;
    let (tenant, account) = (row.try_get("tenant_id")?, row.try_get("account_id")?);
    scope(&mut tx, tenant, account)?;
    let queue = queue_snapshot(&mut tx, tenant, account)?;
    tx.commit()?;
    Ok(super::readiness(tenant, account, &address, outbound, queue))
}

fn queue_snapshot(
    tx: &mut Transaction<'_>,
    tenant: i64,
    account: i64,
) -> Result<(super::QueueUsage, super::QueueActivity), postgres::Error> {
    let status = tx.query_one(
        &format!(
            "WITH usage AS ({QUEUE_USAGE_SQL})
         SELECT pending_messages, pending_bytes, oldest_pending_seconds,
            (SELECT count(*) FROM justobox.outbound_deliveries
             WHERE tenant_id = $1 AND account_id = $2 AND status = 'pending' AND attempts > 0) AS retrying_recipients,
            EXISTS (SELECT 1 FROM justobox.outbound_worker_activity
                    WHERE tenant_id = $1 AND account_id = $2
                      AND polled_at >= statement_timestamp() - make_interval(secs => $3::integer)) AS worker_recently_active
         FROM usage"
        ),
        &[&tenant, &account, &super::WORKER_RECENT_SECONDS],
    )?;
    let usage = queue_usage(&status)?;
    Ok((
        usage,
        super::QueueActivity {
            oldest_pending_seconds: status.try_get("oldest_pending_seconds")?,
            retrying_recipients: status.try_get("retrying_recipients")?,
            worker_recently_active: status.try_get("worker_recently_active")?,
        },
    ))
}

fn browser_sender(tx: &mut Transaction<'_>, session: &str) -> Result<BrowserSender, BrowserError> {
    let identity = tx
        .query_opt(
            "SELECT tenant_id, account_id, address FROM justobox.lock_browser_sender($1)",
            &[&session],
        )?
        .ok_or(BrowserError::Unauthorized)?;
    let address =
        crate::smtp::normalize_address(identity.get(2)).ok_or(BrowserError::Unavailable)?;
    Ok(BrowserSender {
        tenant: identity.get(0),
        account: identity.get(1),
        address,
    })
}

fn submit_composition(
    tx: &mut Transaction<'_>,
    sender: &BrowserSender,
    composition: &Composition,
    outbound: &OutboundScope<'_>,
    files: &[attachments::File],
) -> Result<(Outcome, i64), BrowserError> {
    let message = composition
        .render_with_files(&sender.address, files)
        .map_err(|_| BrowserError::Unavailable)?;
    if !files.is_empty() && crate::mime::Content::parse(message.as_bytes()).is_err() {
        return Err(BrowserError::MessageTooLarge);
    }
    let (local, remote) = deliver_local(
        tx,
        composition.envelope().collect(),
        message.as_bytes(),
        !files.is_empty(),
    )?;
    scope(tx, sender.tenant, sender.account)?;
    let queue_id = queue_browser_send(tx, sender, &remote, message.as_bytes(), outbound)?;
    let send_id = save_sent(
        tx,
        sender,
        composition,
        queue_id,
        message.as_bytes(),
        &remote,
    )?;
    if !files.is_empty() {
        attachments::pin(tx, send_id, &composition.attachment_ids)?;
    }
    if !composition.discard_attachment_ids.is_empty() {
        attachments::discard(tx, &composition.discard_attachment_ids)?;
    }
    Ok((
        Outcome {
            send_id: Some(send_id.to_string()),
            undo: None,
            local,
            queued: i32::try_from(remote.len()).expect("bounded recipients"),
        },
        send_id,
    ))
}

fn queue_browser_send(
    tx: &mut Transaction<'_>,
    sender: &BrowserSender,
    remote: &[String],
    message: &[u8],
    outbound: &OutboundScope<'_>,
) -> Result<Option<i64>, BrowserError> {
    if remote.is_empty() {
        return Ok(None);
    }
    reject_missing_local_recipients(tx, remote)?;
    if !outbound.allows(&sender.address) {
        return Err(BrowserError::OutboundDisabled);
    }
    enqueue(
        tx,
        sender.tenant,
        sender.account,
        &sender.address,
        remote,
        message,
    )?
    .map(Some)
    .ok_or(BrowserError::QueueFull)
}

fn save_sent(
    tx: &mut Transaction<'_>,
    sender: &BrowserSender,
    composition: &Composition,
    queue_id: Option<i64>,
    bytes: &[u8],
    remote: &[String],
) -> Result<i64, postgres::Error> {
    let id = tx
        .query_one(
            "INSERT INTO justobox.sent_messages (tenant_id, account_id, queue_id, subject, raw_message)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
            &[
                &sender.tenant,
                &sender.account,
                &queue_id,
                &composition.subject,
                &bytes,
            ],
        )?
        .get::<_, i64>(0);
    tx.execute(
        "INSERT INTO justobox.sent_recipients (send_id, tenant_id, account_id, recipient, kind, status, role)
         SELECT $1, $2, $3, address, CASE WHEN address = ANY($4) THEN 'remote' ELSE 'local' END,
         CASE WHEN address = ANY($4) THEN 'pending' ELSE 'delivered' END,
         CASE WHEN address = ANY($6) THEN 'bcc' WHEN address = ANY($7) THEN 'cc' ELSE 'to' END
         FROM unnest($5::text[]) AS r(address)",
        &[
            &id,
            &sender.tenant,
            &sender.account,
            &remote,
            &composition.envelope().collect::<Vec<_>>(),
            &composition.bcc,
            &composition.cc,
        ],
    )?;
    Ok(id)
}

fn reject_missing_local_recipients(
    tx: &mut Transaction<'_>,
    recipients: &[String],
) -> Result<(), BrowserError> {
    let hosted: bool = tx
        .query_one(
            "SELECT EXISTS(SELECT 1 FROM justobox.accounts a JOIN unnest($1::text[]) r(address)
         ON lower(split_part(a.address, '@', 2)) = lower(split_part(r.address, '@', 2)))",
            &[&recipients],
        )?
        .get(0);
    if hosted {
        return Err(BrowserError::RecipientUnavailable);
    }
    Ok(())
}

fn configure(tx: &mut Transaction<'_>) -> Result<(), postgres::Error> {
    tx.batch_execute("SET LOCAL synchronous_commit = on; SET LOCAL statement_timeout = '10s'; SET LOCAL lock_timeout = '5s'")
}

fn replay(
    tx: &mut Transaction<'_>,
    key: &str,
    fingerprint: &[u8],
) -> Result<Option<Outcome>, BrowserError> {
    tx.execute(
        "DELETE FROM justobox.browser_send_keys WHERE created_at < now() - make_interval(days => $1)",
        &[&SEND_KEY_RETENTION_DAYS],
    )?;
    let row = tx.query_opt(
        "SELECT fingerprint, local_count, queued_count, send_id FROM justobox.browser_send_keys WHERE key = $1",
        &[&key],
    )?;
    row.map(|row| {
        if row.get::<_, &[u8]>(0) != fingerprint {
            return Err(BrowserError::Conflict);
        }
        Ok(Outcome {
            local: row.get(1),
            queued: row.get(2),
            send_id: row.get::<_, Option<i64>>(3).map(|id| id.to_string()),
            undo: None,
        })
    })
    .transpose()
}

pub(crate) fn accept_smtp(
    credential: &(String, String),
    recipients: &[String],
    bytes: &[u8],
) -> Result<(), Error> {
    let archive = attachments::archive_candidate(bytes);
    let mut db = database::connect(database::Role::Runtime, database::Application::Submission)?;
    let mut tx = db.transaction()?;
    configure(&mut tx)?;
    let identity = tx
        .query_opt(
            "SELECT * FROM justobox.submission_identity($1, $2)",
            &[&credential.1, &credential.0],
        )?
        .ok_or("submission authorization revoked")?;
    let tenant: i64 = identity.get(0);
    let account: i64 = identity.get(1);
    let recipients: Vec<_> = recipients
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let (_, remote) =
        deliver_local(&mut tx, recipients, bytes, archive).map_err(|_| "local delivery failed")?;
    if !remote.is_empty() {
        enqueue(&mut tx, tenant, account, &credential.0, &remote, bytes)?
            .ok_or("outbound queue full")?;
    }
    tx.commit()?;
    Ok(())
}

fn deliver_local(
    tx: &mut postgres::Transaction<'_>,
    recipients: Vec<&String>,
    bytes: &[u8],
    archive: bool,
) -> Result<(i32, Vec<String>), BrowserError> {
    let mut count = 0;
    let mut remote = Vec::new();
    for address in recipients {
        let local = tx.query_opt(
            "SELECT * FROM justobox.submission_recipient($1)",
            &[address],
        )?;
        if let Some(local) = local {
            if !local.get::<_, bool>(2) {
                return Err(BrowserError::RecipientUnavailable);
            }
            let target_tenant: i64 = local.get(0);
            let target_account: i64 = local.get(1);
            scope(tx, target_tenant, target_account)?;
            tx.execute(
                "INSERT INTO justobox.messages (tenant_id, account_id, raw_message, archive_pending)
                 VALUES ($1, $2, $3, $4)",
                &[&target_tenant, &target_account, &bytes, &archive],
            )?;
            count += 1;
        } else {
            remote.push(address.clone());
        }
    }
    Ok((count, remote))
}

fn enqueue(
    tx: &mut postgres::Transaction<'_>,
    tenant: i64,
    account: i64,
    sender: &str,
    remote: &[String],
    bytes: &[u8],
) -> Result<Option<i64>, Error> {
    scope(tx, tenant, account)?;
    let usage = queue_usage(&tx.query_one(QUEUE_USAGE_SQL, &[&tenant, &account])?)?;
    if usage.pending_messages >= super::MAX_PENDING_MESSAGES
        || usage.pending_bytes + bytes.len() as i64 > super::MAX_PENDING_BYTES
    {
        return Ok(None);
    }
    let row = tx.query_one(
        "INSERT INTO justobox.outbound_queue (tenant_id, account_id, sender, recipients, raw_message) VALUES ($1, $2, $3, $4, $5) RETURNING id",
        &[&tenant, &account, &sender, &remote, &bytes],
    )?;
    Ok(Some(row.get(0)))
}

const QUEUE_USAGE_SQL: &str = "SELECT count(*) AS pending_messages,
            COALESCE(sum(octet_length(raw_message)), 0)::bigint AS pending_bytes,
            CASE WHEN min(created_at) IS NOT NULL THEN
                greatest(0, extract(epoch FROM statement_timestamp() - min(created_at)))::bigint
            END AS oldest_pending_seconds
     FROM justobox.outbound_queue WHERE tenant_id = $1 AND account_id = $2 AND completed_at IS NULL";

fn queue_usage(row: &postgres::Row) -> Result<super::QueueUsage, postgres::Error> {
    Ok(super::QueueUsage {
        pending_messages: row.try_get("pending_messages")?,
        pending_bytes: row.try_get("pending_bytes")?,
    })
}

fn scope(tx: &mut postgres::Transaction<'_>, tenant: i64, account: i64) -> Result<(), Error> {
    tx.query_one(
        "SELECT set_config('justobox.tenant_id', $1, true), set_config('justobox.account_id', $2, true)",
        &[&tenant.to_string(), &account.to_string()],
    )?;
    Ok(())
}
