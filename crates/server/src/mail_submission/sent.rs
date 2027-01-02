//! Sent history: durable sender copies and per-recipient outcomes. Retention is
//! separate from the outbound queue, so these rows survive its terminal cleanup.
use crate::{database, mailbox::Error};
use postgres::{Row, Transaction};
use serde::Serialize;

// The inbox uses the same page size to detect whether another page may exist.
const SENT_PAGE_SIZE: i64 = 25;
const SENT_PURGE_BATCH_SIZE: i64 = 10;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentList {
    pub sends: Vec<SentItem>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentItem {
    pub id: String,
    pub sent_at: String,
    pub subject: String,
    pub recipients: Vec<SentRecipient>,
    pub read: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentRecipient {
    pub address: String,
    pub kind: String,
    pub role: RecipientRole,
    pub status: String,
    pub last_code: Option<i32>,
    pub attempts: i32,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RecipientRole {
    To,
    Cc,
    Bcc,
}

#[derive(Serialize)]
pub struct SentBody {
    text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<crate::mime::Attachment>,
}

/// Read the plain-text body from the MIME copy generated at acceptance.
pub fn read(tenant: i64, account: i64, id: i64) -> Result<Option<SentBody>, Error> {
    load(tenant, account, id)?
        .map(|raw| {
            let message = mail_parser::MessageParser::default()
                .parse(&raw)
                .ok_or("invalid Sent copy")?;
            let attachments = crate::mime::Content::parse(&raw)
                .ok()
                .and_then(|content| content.attachments("/sent/message", id).ok())
                .unwrap_or_default();
            Ok(SentBody {
                text: message.body_text(0).unwrap_or_default().into_owned(),
                attachments,
            })
        })
        .transpose()
}

pub fn attachment(tenant: i64, account: i64, id: i64, part: u32) -> Result<Option<Vec<u8>>, Error> {
    Ok(load(tenant, account, id)?.and_then(|raw| {
        crate::mime::Content::parse(&raw)
            .ok()?
            .attachment(part)
            .ok()
    }))
}

pub fn load(tenant: i64, account: i64, id: i64) -> Result<Option<Vec<u8>>, Error> {
    let mut db = database::connect(database::Role::Runtime, database::Application::Sent)?;
    let mut tx = db.transaction()?;
    scope(&mut tx, tenant, account)?;
    let row = tx.query_opt(
        "SELECT raw_message FROM justobox.sent_messages
         WHERE tenant_id=$1 AND account_id=$2 AND id=$3 AND created_at >= now()-make_interval(days=>(SELECT sent_retention_days FROM justobox.outbound_policy))",
        &[&tenant, &account, &id],
    )?;
    tx.commit()?;
    Ok(row.map(|row| row.get(0)))
}

/// Account-scoped recent sends, newest first, bounded to one page.
pub fn list(tenant: i64, account: i64, before: Option<i64>) -> Result<SentList, Error> {
    let mut db = database::connect(database::Role::Runtime, database::Application::Sent)?;
    let mut tx = db
        .build_transaction()
        .isolation_level(postgres::IsolationLevel::RepeatableRead)
        .read_only(true)
        .start()?;
    scope(&mut tx, tenant, account)?;
    let rows = tx.query(
        "SELECT id, to_char(created_at AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), subject, is_read \
         FROM justobox.sent_messages WHERE tenant_id=$1 AND account_id=$2 AND NOT archived AND created_at >= now()-make_interval(days=>(SELECT sent_retention_days FROM justobox.outbound_policy)) AND ($3::bigint IS NULL OR id<$3) \
         ORDER BY id DESC LIMIT $4",
        &[&tenant, &account, &before, &SENT_PAGE_SIZE],
    )?;
    let ids: Vec<i64> = rows.iter().map(|row| row.get(0)).collect();
    let outcomes = recipient_rows(&mut tx, &ids)?;
    tx.commit()?;
    Ok(SentList {
        sends: rows.iter().map(|row| item(row, &outcomes)).collect(),
    })
}

fn item(row: &Row, outcomes: &[Row]) -> SentItem {
    let id: i64 = row.get(0);
    SentItem {
        id: id.to_string(),
        sent_at: row.get(1),
        subject: row.get(2),
        read: row.get(3),
        recipients: outcomes
            .iter()
            .filter(|outcome| outcome.get::<_, i64>(0) == id)
            .map(recipient)
            .collect(),
    }
}

pub(super) fn recipients(
    tx: &mut Transaction<'_>,
    id: i64,
) -> Result<Vec<SentRecipient>, postgres::Error> {
    Ok(recipient_rows(tx, &[id])?.iter().map(recipient).collect())
}

fn recipient_rows(tx: &mut Transaction<'_>, send_ids: &[i64]) -> Result<Vec<Row>, postgres::Error> {
    tx.query(
        "SELECT r.send_id, recipient, kind, status, last_code, attempts, u.send_id IS NOT NULL, r.role
         FROM justobox.sent_recipients r LEFT JOIN justobox.browser_undo_requests u USING(send_id)
         WHERE r.send_id=ANY($1) ORDER BY recipient",
        &[&send_ids],
    )
}

fn recipient(row: &Row) -> SentRecipient {
    let kind: String = row.get(2);
    let status: String = row.get(3);
    let undo_requested: bool = row.get(6);
    let status = if undo_requested && kind == "remote" && status == "pending" {
        "cancelled".into()
    } else {
        status
    };
    SentRecipient {
        address: row.get(1),
        kind,
        role: match row.get::<_, &str>(7) {
            "bcc" => RecipientRole::Bcc,
            "cc" => RecipientRole::Cc,
            _ => RecipientRole::To,
        },
        status,
        last_code: row.get(4),
        attempts: row.get(5),
    }
}

/// Reflect one relay outcome on the linked Send, if the send has a Sent record.
pub(crate) fn sync_delivery(
    tx: &mut Transaction<'_>,
    queue_id: i64,
    recipient: &str,
    status: &str,
    code: Option<i32>,
    attempts: i32,
) -> Result<(), Error> {
    tx.execute(
        "UPDATE justobox.sent_recipients r SET status=$3, last_code=$4, attempts=$5, updated_at=now() \
         FROM justobox.sent_messages m WHERE r.send_id=m.id AND m.queue_id=$1 AND r.recipient=$2",
        &[&queue_id, &recipient, &status, &code, &attempts],
    )?;
    Ok(())
}

/// Mark still-pending recipients cancelled when the operator cancels a queue entry.
pub(crate) fn sync_cancellation(tx: &mut Transaction<'_>, queue_id: i64) -> Result<(), Error> {
    tx.execute(
        "UPDATE justobox.sent_recipients r SET status='cancelled', updated_at=now() \
         FROM justobox.sent_messages m WHERE r.send_id=m.id AND m.queue_id=$1 AND r.status='pending'",
        &[&queue_id],
    )?;
    Ok(())
}

/// Opportunistic, bounded Sent purge under the caller's account scope. Sent is
/// retained 30 days, independent of the queue's seven-day terminal cleanup.
pub(crate) fn purge_expired(tx: &mut Transaction<'_>) -> Result<(), Error> {
    tx.execute(
        "DELETE FROM justobox.sent_messages WHERE id IN ( \
         SELECT id FROM justobox.sent_messages WHERE created_at < now()-make_interval(days=>(SELECT sent_retention_days FROM justobox.outbound_policy)) \
         ORDER BY created_at, id LIMIT $1)",
        &[&SENT_PURGE_BATCH_SIZE],
    )?;
    Ok(())
}

fn scope(tx: &mut Transaction<'_>, tenant: i64, account: i64) -> Result<(), Error> {
    tx.query_one(
        "SELECT set_config('justobox.tenant_id',$1,true), set_config('justobox.account_id',$2,true)",
        &[&tenant.to_string(), &account.to_string()],
    )?;
    Ok(())
}
