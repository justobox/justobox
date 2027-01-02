use crate::mailbox::Error;
use postgres::{Row, Transaction};

const COMPLETED_QUEUE_RETENTION_DAYS: i32 = 7;
const QUEUE_PURGE_BATCH_SIZE: i64 = 10;
const BROWSER_UNDO_BATCH_SIZE: i64 = 10;

pub(super) fn authorize(tx: &mut Transaction<'_>, token: &str, sender: &str) -> Result<(), Error> {
    let authorized: bool = tx
        .query_one(
            "SELECT justobox.outbound_authorize($1,$2)",
            &[&token, &sender],
        )?
        .get(0);
    if !authorized {
        return Err("outbound authorization unavailable".into());
    }
    Ok(())
}

pub(super) fn scope_worker(
    tx: &mut Transaction<'_>,
    domain: &str,
) -> Result<Option<String>, Error> {
    Ok(tx
        .query_one(
            "SELECT justobox.outbound_worker_scope($1,$2)",
            &[
                &domain,
                &(crate::mail_submission::WORKER_RECENT_SECONDS / 2),
            ],
        )?
        .get(0))
}

pub(super) fn record_poll(tx: &mut Transaction<'_>) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO justobox.outbound_worker_activity(tenant_id,account_id,polled_at)
         VALUES (current_setting('justobox.tenant_id')::bigint,
                 current_setting('justobox.account_id')::bigint,statement_timestamp())
         ON CONFLICT (tenant_id,account_id) DO UPDATE SET polled_at=excluded.polled_at",
        &[],
    )?;
    Ok(())
}

pub(super) fn maintain(tx: &mut Transaction<'_>, sender: &str) -> Result<(), Error> {
    tx.execute(
        "DELETE FROM justobox.outbound_queue WHERE id IN (
            SELECT id FROM justobox.outbound_queue WHERE completed_at < now() - make_interval(days => $1)
            ORDER BY completed_at, id LIMIT $2
        )",
        &[&COMPLETED_QUEUE_RETENTION_DAYS, &QUEUE_PURGE_BATCH_SIZE],
    )?;
    finish_browser_undos(tx, sender)?;
    crate::mail_submission::sent::purge_expired(tx)?;
    initialize(tx, None)
}

fn finish_browser_undos(tx: &mut Transaction<'_>, sender: &str) -> Result<(), Error> {
    let requests = tx.query(
        "SELECT q.id FROM justobox.browser_undo_requests u
         JOIN justobox.sent_messages m ON m.id=u.send_id
         JOIN justobox.outbound_queue q ON q.id=m.queue_id
         WHERE q.sender=$1 AND q.completed_at IS NULL ORDER BY q.id LIMIT $2",
        &[&sender, &BROWSER_UNDO_BATCH_SIZE],
    )?;
    for row in requests {
        cancel(tx, sender, row.get(0))?;
    }
    Ok(())
}

fn initialize(tx: &mut Transaction<'_>, queue_id: Option<i64>) -> Result<(), Error> {
    tx.execute(
        "INSERT INTO justobox.outbound_deliveries(queue_id,tenant_id,account_id,recipient)
        SELECT q.id,q.tenant_id,q.account_id,r.address FROM justobox.outbound_queue q
        CROSS JOIN LATERAL unnest(q.recipients) r(address)
        WHERE q.completed_at IS NULL AND ($1::bigint IS NULL OR q.id=$1)
        ON CONFLICT DO NOTHING",
        &[&queue_id],
    )?;
    Ok(())
}

pub(super) fn claim(tx: &mut Transaction<'_>, sender: &str) -> Result<Option<Row>, Error> {
    Ok(tx.query_opt(
        "SELECT d.queue_id,d.recipient,q.raw_message,
            justobox.outbound_domain_is_hosted(d.recipient) AS hosted,
            d.attempts,(extract(epoch FROM now())-extract(epoch FROM q.created_at))::double precision AS age_seconds
        FROM justobox.outbound_deliveries d JOIN justobox.outbound_queue q ON q.id=d.queue_id
        CROSS JOIN justobox.outbound_policy p
        WHERE d.status='pending' AND d.next_attempt_at<=now()
          AND q.sender=$1 AND q.completed_at IS NULL AND q.created_at+make_interval(secs=>p.undo_seconds)<=statement_timestamp()
          AND NOT EXISTS (SELECT 1 FROM justobox.browser_undo_requests u
            JOIN justobox.sent_messages m ON m.id=u.send_id WHERE m.queue_id=q.id)
        ORDER BY d.next_attempt_at,q.id,d.recipient LIMIT 1 FOR UPDATE OF d",
        &[&sender],
    )?)
}

pub(super) fn cancel(tx: &mut Transaction<'_>, sender: &str, id: i64) -> Result<(), Error> {
    if tx
        .query_opt(
            "SELECT id FROM justobox.outbound_queue
            WHERE id=$1 AND sender=$2 AND completed_at IS NULL FOR UPDATE",
            &[&id, &sender],
        )?
        .is_none()
    {
        return Err("queue entry unavailable for cancellation".into());
    }
    initialize(tx, Some(id))?;
    tx.execute(
        "UPDATE justobox.outbound_deliveries SET status='cancelled' WHERE queue_id=$1 AND status='pending'",
        &[&id],
    )?;
    crate::mail_submission::sent::sync_cancellation(tx, id)?;
    complete(tx, id)
}

pub(super) fn record(
    tx: &mut Transaction<'_>,
    row: &Row,
    status: &str,
    code: Option<i32>,
    retry_delay: f64,
) -> Result<(), Error> {
    let id: i64 = row.get("queue_id");
    let recipient: &str = row.get("recipient");
    let saved = tx.query_opt(
        "UPDATE justobox.outbound_deliveries SET status=$3,attempts=least(32,attempts+1),last_code=$4,
            next_attempt_at=CASE WHEN $3='pending' THEN now()+make_interval(secs=>$5) ELSE now() END
        WHERE queue_id=$1 AND recipient=$2 AND status='pending' RETURNING attempts",
        &[&id, &recipient, &status, &code, &retry_delay],
    )?;
    let attempts: i32 = saved.ok_or("outbound delivery unavailable")?.get(0);
    crate::mail_submission::sent::sync_delivery(tx, id, recipient, status, code, attempts)?;
    complete(tx, id)
}

fn complete(tx: &mut Transaction<'_>, id: i64) -> Result<(), Error> {
    tx.execute(
        "UPDATE justobox.outbound_queue q SET completed_at=now() WHERE q.id=$1 AND q.completed_at IS NULL
        AND NOT EXISTS(SELECT 1 FROM justobox.outbound_deliveries d WHERE d.queue_id=q.id AND d.status='pending')",
        &[&id],
    )?;
    Ok(())
}
