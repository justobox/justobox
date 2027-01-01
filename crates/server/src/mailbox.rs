//! Internal storage boundary. Mailbox identities must come from trusted authentication.
//! Attachment-bearing messages keep their exact wire bytes when archived to S3.

use postgres::{Client, Transaction};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub const MAX_MESSAGE_BYTES: usize = 35_000_000;
pub const MAX_RECIPIENTS: usize = 100;
pub const MAX_DELIVERY_BYTES: usize = 70_000_000;
pub(crate) const MAX_MAILBOX_ADDRESS_BYTES: usize = 254;

#[derive(Clone, Copy)]
pub struct Mailbox {
    pub(crate) tenant: i64,
    pub(crate) account: i64,
}

impl Mailbox {
    /// Both identifiers must be supplied by the trusted account/authentication layer.
    pub fn new(tenant: i64, account: i64) -> Self {
        Self { tenant, account }
    }
}

pub struct MessageSummary {
    pub id: i64,
    pub size: i32,
}

pub struct Store {
    client: Client,
}

fn scoped(transaction: &mut Transaction<'_>, mailbox: Mailbox) -> Result<(), Error> {
    transaction.query_one(
        "SELECT set_config('justobox.tenant_id', $1, true), \
         set_config('justobox.account_id', $2, true)",
        &[&mailbox.tenant.to_string(), &mailbox.account.to_string()],
    )?;
    Ok(())
}

fn recipient(transaction: &mut Transaction<'_>, address: &str) -> Result<Mailbox, Error> {
    let row = transaction
        .query_opt(
            "SELECT tenant_id, account_id FROM justobox.accounts WHERE address = $1 AND active",
            &[&address],
        )?
        .ok_or("unknown recipient")?;
    Ok(Mailbox::new(row.get(0), row.get(1)))
}

fn validate<'a>(recipients: &'a [String], bytes: &[u8]) -> Result<Vec<&'a String>, Error> {
    if bytes.is_empty() || bytes.len() > MAX_MESSAGE_BYTES {
        return Err("invalid message size".into());
    }
    if recipients.is_empty() || recipients.len() > MAX_RECIPIENTS {
        return Err("invalid recipient count".into());
    }
    let unique: Vec<_> = recipients
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if bytes.len() * unique.len() > MAX_DELIVERY_BYTES {
        return Err("delivery too large".into());
    }
    if unique
        .iter()
        .any(|address| address.len() > MAX_MAILBOX_ADDRESS_BYTES)
    {
        return Err("recipient too long".into());
    }
    Ok(unique)
}

impl Store {
    pub fn new(client: Client) -> Self {
        Self { client }
    }

    pub fn recipient_exists(&mut self, address: &str) -> Result<bool, Error> {
        Ok(self
            .client
            .query_opt(
                "SELECT 1 FROM justobox.accounts WHERE address = $1 AND active",
                &[&address],
            )?
            .is_some())
    }

    /// Returns only after all recipients' copies commit. Retrying can create duplicates.
    pub fn accept(&mut self, recipients: &[String], bytes: &[u8]) -> Result<Vec<i64>, Error> {
        self.accept_scanned(recipients, bytes, None)
    }

    pub(crate) fn accept_scanned(
        &mut self,
        recipients: &[String],
        bytes: &[u8],
        scan: Option<&crate::smtp::spam::Scan>,
    ) -> Result<Vec<i64>, Error> {
        let scan = scan.map(serde_json::to_string).transpose()?;
        let recipients = validate(recipients, bytes)?;
        let archive = crate::attachments::archive_candidate(bytes);
        let mut transaction = self.client.transaction()?;
        transaction.batch_execute("SET LOCAL synchronous_commit = on")?;
        let mut ids = Vec::new();
        for address in recipients {
            let mailbox = recipient(&mut transaction, address)?;
            scoped(&mut transaction, mailbox)?;
            let row = transaction.query_one(
                "INSERT INTO justobox.messages (tenant_id, account_id, raw_message, archive_pending) \
                 VALUES ($1, $2, $3, $4) RETURNING id",
                &[&mailbox.tenant, &mailbox.account, &bytes, &archive],
            )?;
            let id: i64 = row.get(0);
            if let Some(scan) = &scan {
                transaction.execute(
                    "INSERT INTO justobox.inbound_spam_results (message_id, result) VALUES ($1, $2::text::jsonb)",
                    &[&id, scan],
                )?;
            }
            ids.push(id);
        }
        transaction.commit()?;
        Ok(ids)
    }

    pub fn list(
        &mut self,
        mailbox: Mailbox,
        before: Option<i64>,
    ) -> Result<Vec<MessageSummary>, Error> {
        let mut transaction = self.client.transaction()?;
        scoped(&mut transaction, mailbox)?;
        let rows = transaction.query(
            "SELECT id, coalesce(object_size, octet_length(raw_message)) FROM justobox.messages \
             WHERE tenant_id = $1 AND account_id = $2 AND ($3::bigint IS NULL OR id < $3) \
             ORDER BY id DESC LIMIT 100",
            &[&mailbox.tenant, &mailbox.account, &before],
        )?;
        transaction.commit()?;
        Ok(rows
            .into_iter()
            .map(|row| MessageSummary {
                id: row.get(0),
                size: row.get(1),
            })
            .collect())
    }

    pub fn read(&mut self, mailbox: Mailbox, id: i64) -> Result<Option<Vec<u8>>, Error> {
        self.read_bounded(mailbox, id, MAX_MESSAGE_BYTES)
    }

    /// Read at most `limit + 1` bytes, allowing callers to reject oversize messages
    /// before allocating their complete raw content. The result may be truncated.
    pub fn read_bounded(
        &mut self,
        mailbox: Mailbox,
        id: i64,
        limit: usize,
    ) -> Result<Option<Vec<u8>>, Error> {
        let length = i32::try_from(limit)?
            .checked_add(1)
            .ok_or("invalid read limit")?;
        let mut transaction = self.client.transaction()?;
        scoped(&mut transaction, mailbox)?;
        let row = transaction.query_opt(
            "SELECT substring(raw_message FROM 1 FOR $4), object_size, object_digest
             FROM justobox.messages WHERE tenant_id = $1 AND account_id = $2 AND id = $3",
            &[&mailbox.tenant, &mailbox.account, &id, &length],
        )?;
        transaction.commit()?;
        row.map(|row| archived_or_inline(row, mailbox, id, length as usize))
            .transpose()
    }
}

fn archived_or_inline(
    row: postgres::Row,
    mailbox: Mailbox,
    id: i64,
    length: usize,
) -> Result<Vec<u8>, Error> {
    if let Some(raw) = row.get(0) {
        return Ok(raw);
    }
    let size: i32 = row.get(1);
    let digest: Vec<u8> = row.get(2);
    let mut raw = crate::attachments::read_archive(mailbox, id, size as u64, &digest)?;
    raw.truncate(length);
    Ok(raw)
}
