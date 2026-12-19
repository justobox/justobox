use super::{Folder, FolderPage, MessageId, Placement, FOLDER_PAGE_SIZE};
use justobox_server::{auth::Identity, database, mailbox::Error};
use postgres::Transaction;

const SENT_VISIBLE: &str =
    "created_at >= now()-make_interval(days=>(SELECT sent_retention_days FROM justobox.outbound_policy))";

fn scoped<T>(
    identity: &Identity,
    operation: impl FnOnce(&mut Transaction<'_>) -> Result<T, Error>,
) -> Result<T, Error> {
    let mut client = database::connect(database::Role::Runtime, database::Application::Content)?;
    let mut tx = client.transaction()?;
    tx.query_one(
        "SELECT set_config('justobox.tenant_id',$1,true), set_config('justobox.account_id',$2,true)",
        &[&identity.tenant.to_string(), &identity.account.to_string()],
    )?;
    let result = operation(&mut tx)?;
    tx.commit()?;
    Ok(result)
}

fn source(id: MessageId) -> (&'static str, &'static str) {
    if id.origin == Folder::Inbox {
        ("justobox.messages", "true")
    } else {
        ("justobox.sent_messages", SENT_VISIBLE)
    }
}

pub(super) fn placement(identity: &Identity, id: MessageId) -> Result<Option<Placement>, Error> {
    let (table, visible) = source(id);
    scoped(identity, |tx| {
        let row = tx.query_opt(
            &format!("SELECT archived FROM {table} WHERE id=$1 AND {visible}"),
            &[&id.local],
        )?;
        Ok(row.map(|row| Placement::new(id, row.get(0))))
    })
}

pub(super) fn set_archived(
    identity: &Identity,
    id: MessageId,
    archived: bool,
) -> Result<Option<Placement>, Error> {
    let (table, visible) = source(id);
    scoped(identity, |tx| {
        let row = tx.query_opt(
            &format!("UPDATE {table} SET archived=$2 WHERE id=$1 AND {visible} RETURNING archived"),
            &[&id.local, &archived],
        )?;
        Ok(row.map(|row| Placement::new(id, row.get(0))))
    })
}

pub(super) fn page(
    identity: &Identity,
    folder: Folder,
    position: i64,
) -> Result<FolderPage, Error> {
    let archived = folder == Folder::Archive;
    let statement = if archived {
        format!("SELECT id, received FROM (
                    SELECT id, true AS received, received_at AS date FROM justobox.messages WHERE archived
                    UNION ALL
                    SELECT id, false, created_at FROM justobox.sent_messages WHERE archived AND {SENT_VISIBLE}
                ) AS copies ORDER BY date DESC, received, id DESC LIMIT $1 OFFSET $2")
    } else {
        "SELECT id, true FROM justobox.messages WHERE NOT archived ORDER BY id DESC LIMIT $1 OFFSET $2".into()
    };
    scoped(identity, |tx| {
        let rows = tx.query(&statement, &[&(FOLDER_PAGE_SIZE + 1), &position])?;
        Ok(FolderPage {
            has_more: rows.len() > FOLDER_PAGE_SIZE as usize,
            messages: rows
                .into_iter()
                .take(FOLDER_PAGE_SIZE as usize)
                .map(|row| {
                    let origin = if row.get(1) {
                        Folder::Inbox
                    } else {
                        Folder::Sent
                    };
                    Placement::new(
                        MessageId {
                            local: row.get(0),
                            origin,
                        },
                        archived,
                    )
                })
                .collect(),
        })
    })
}
