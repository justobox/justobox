use super::{BrowserError, Composition, Outcome};
use crate::{database, mailbox::Error};
use postgres::Transaction;

pub(super) fn send(
    composition: &Composition,
    session: &str,
    key: &str,
    fingerprint: &[u8],
    outbound_sender: Option<&str>,
) -> Result<Outcome, BrowserError> {
    let mut db = database::connect("justobox_runtime", "justobox-browser-send")?;
    let mut tx = db.transaction()?;
    configure(&mut tx)?;
    let sender = browser_sender(&mut tx, session)?;
    if !composition.matches_account(sender.tenant, sender.account) {
        return Err(BrowserError::AccountChanged);
    }
    scope(&mut tx, sender.tenant, sender.account)?;
    if let Some(outcome) = replay(&mut tx, key, fingerprint)? {
        tx.commit()?;
        return Ok(outcome);
    }
    super::sent::purge_expired(&mut tx)?;
    let retained = tx
        .query_one("SELECT count(*) FROM justobox.browser_send_keys", &[])?
        .get::<_, i64>(0);
    if retained >= 10_000 {
        return Err(BrowserError::Unavailable);
    }
    let (outcome, send_id) = submit_composition(&mut tx, &sender, composition, outbound_sender)?;
    tx.execute(
        "INSERT INTO justobox.browser_send_keys(tenant_id,account_id,key,fingerprint,local_count,queued_count,send_id)
         VALUES($1,$2,$3,$4,$5,$6,$7)",
        &[&sender.tenant, &sender.account, &key, &fingerprint, &outcome.local, &outcome.queued, &send_id],
    )?;
    tx.commit()?;
    Ok(outcome)
}

struct BrowserSender {
    tenant: i64,
    account: i64,
    address: String,
    date: String,
    message_id: String,
}

fn browser_sender(tx: &mut Transaction<'_>, session: &str) -> Result<BrowserSender, BrowserError> {
    let identity = tx
        .query_opt(
            "SELECT * FROM justobox.browser_submission_identity($1)",
            &[&session],
        )?
        .ok_or(BrowserError::Unauthorized)?;
    let address =
        crate::smtp::normalize_address(identity.get(2)).ok_or(BrowserError::Unavailable)?;
    Ok(BrowserSender {
        tenant: identity.get(0),
        account: identity.get(1),
        address,
        date: identity.get(3),
        message_id: identity.get(4),
    })
}

fn submit_composition(
    tx: &mut Transaction<'_>,
    sender: &BrowserSender,
    composition: &Composition,
    outbound_sender: Option<&str>,
) -> Result<(Outcome, i64), BrowserError> {
    let message = composition.mime(&sender.address, &sender.date, &sender.message_id);
    let (local, remote) = deliver_local(
        tx,
        composition.recipients.iter().collect(),
        message.as_bytes(),
    )?;
    scope(tx, sender.tenant, sender.account)?;
    let queue_id = if remote.is_empty() {
        None
    } else {
        reject_missing_local_recipients(tx, &remote)?;
        if outbound_sender != Some(&sender.address) {
            return Err(BrowserError::OutboundDisabled);
        }
        Some(enqueue(
            tx,
            sender.tenant,
            sender.account,
            &sender.address,
            &remote,
            message.as_bytes(),
        )?)
    };
    let send_id = save_sent(
        tx,
        sender,
        composition,
        queue_id,
        message.as_bytes(),
        &remote,
    )?;
    Ok((
        Outcome {
            send_id: Some(send_id.to_string()),
            local,
            queued: i32::try_from(remote.len()).expect("bounded recipients"),
        },
        send_id,
    ))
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
            "INSERT INTO justobox.sent_messages(tenant_id,account_id,queue_id,subject,raw_message)
         VALUES($1,$2,$3,$4,$5) RETURNING id",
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
        "INSERT INTO justobox.sent_recipients(send_id,tenant_id,account_id,recipient,kind,status)
         SELECT $1,$2,$3,address, CASE WHEN address=ANY($4) THEN 'remote' ELSE 'local' END,
         CASE WHEN address=ANY($4) THEN 'pending' ELSE 'delivered' END
         FROM unnest($5::text[]) AS r(address)",
        &[
            &id,
            &sender.tenant,
            &sender.account,
            &remote,
            &composition.recipients,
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
         ON lower(split_part(a.address,'@',2))=lower(split_part(r.address,'@',2)))",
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
        "DELETE FROM justobox.browser_send_keys WHERE created_at < now()-interval '7 days'",
        &[],
    )?;
    let row = tx.query_opt(
        "SELECT fingerprint,local_count,queued_count,send_id FROM justobox.browser_send_keys WHERE key=$1",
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
        })
    })
    .transpose()
}

pub(crate) fn accept_smtp(
    credential: &(String, String),
    recipients: &[String],
    bytes: &[u8],
) -> Result<(), Error> {
    let mut db = database::connect("justobox_runtime", "justobox-submission")?;
    let mut tx = db.transaction()?;
    configure(&mut tx)?;
    let identity = tx
        .query_opt(
            "SELECT * FROM justobox.submission_identity($1,$2)",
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
        deliver_local(&mut tx, recipients, bytes).map_err(|_| "local delivery failed")?;
    if !remote.is_empty() {
        enqueue(&mut tx, tenant, account, &credential.0, &remote, bytes)?;
    }
    tx.commit()?;
    Ok(())
}

fn deliver_local(
    tx: &mut postgres::Transaction<'_>,
    recipients: Vec<&String>,
    bytes: &[u8],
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
                "INSERT INTO justobox.messages(tenant_id,account_id,raw_message) VALUES($1,$2,$3)",
                &[&target_tenant, &target_account, &bytes],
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
) -> Result<i64, Error> {
    scope(tx, tenant, account)?;
    let usage = tx.query_one("SELECT count(*),COALESCE(sum(octet_length(raw_message)),0)::bigint FROM justobox.outbound_queue WHERE tenant_id=$1 AND account_id=$2 AND completed_at IS NULL", &[&tenant,&account])?;
    if usage.get::<_, i64>(0) >= 100
        || usage.get::<_, i64>(1) + bytes.len() as i64 > 100 * 1024 * 1024
    {
        return Err("outbound queue full".into());
    }
    Ok(tx.query_one("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) VALUES($1,$2,$3,$4,$5) RETURNING id", &[&tenant,&account,&sender,&remote,&bytes])?.get(0))
}

fn scope(tx: &mut postgres::Transaction<'_>, tenant: i64, account: i64) -> Result<(), Error> {
    tx.query_one(
        "SELECT set_config('justobox.tenant_id',$1,true),set_config('justobox.account_id',$2,true)",
        &[&tenant.to_string(), &account.to_string()],
    )?;
    Ok(())
}
