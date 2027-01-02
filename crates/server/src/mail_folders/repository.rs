use super::{
    BatchResult, CustomFolder, Folder, FolderList, FolderPage, MessageId, MoveCommand, MoveResult,
    Outcome, Placement, FOLDER_PAGE_SIZE, MAX_CUSTOM_FOLDERS, RETAINED_DELETED_FOLDERS,
};
use justobox_server::{auth::Identity, database, mailbox::Error};
use postgres::{Row, Transaction};
use std::collections::BTreeSet;

const SENT_VISIBLE: &str =
    "created_at >= now()-make_interval(days=>(SELECT sent_retention_days FROM justobox.outbound_policy))";
const STATE_COLUMNS: &str = "archived, folder_override, move_revision, is_read";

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

fn placement_row(id: MessageId, row: &Row, offset: usize) -> Placement {
    let archived: bool = row.get(offset);
    let key: Option<&str> = row.get(offset + 1);
    let folder =
        key.and_then(Folder::parse)
            .unwrap_or(if archived { Folder::Archive } else { id.origin });
    Placement::new(id, folder, row.get(offset + 2), row.get(offset + 3))
}

pub(super) fn placement(identity: &Identity, id: MessageId) -> Result<Outcome<Placement>, Error> {
    let (table, visible) = source(id);
    scoped(identity, |tx| {
        let row = tx.query_opt(
            &format!("SELECT {STATE_COLUMNS} FROM {table} WHERE id=$1 AND {visible}"),
            &[&id.local],
        )?;
        Ok(row.map_or(Outcome::Missing, |row| {
            Outcome::Success(placement_row(id, &row, 0))
        }))
    })
}

pub(super) fn set_read(
    identity: &Identity,
    id: MessageId,
    read: bool,
) -> Result<Outcome<Placement>, Error> {
    let (table, visible) = source(id);
    scoped(identity, |tx| {
        let row = tx.query_opt(
            &format!(
                "UPDATE {table} SET is_read=$2 WHERE id=$1 AND {visible} RETURNING {STATE_COLUMNS}"
            ),
            &[&id.local, &read],
        )?;
        Ok(row.map_or(Outcome::Missing, |row| {
            Outcome::Success(placement_row(id, &row, 0))
        }))
    })
}

pub(super) fn move_to(
    identity: &Identity,
    commands: Vec<MoveCommand>,
    destinations: BTreeSet<i64>,
) -> Result<Outcome<BatchResult>, Error> {
    scoped(identity, |tx| {
        if !lock_destinations(tx, &destinations)? {
            return Ok(Outcome::Missing);
        }
        let originals = match lock_messages(tx, &commands)? {
            Outcome::Success(originals) => originals,
            Outcome::Missing => return Ok(Outcome::Missing),
            Outcome::Conflict(message) => return Ok(Outcome::Conflict(message)),
        };
        let moved = commands
            .into_iter()
            .zip(originals)
            .map(|(command, original)| update_placement(tx, command, original))
            .collect::<Result<_, _>>()?;
        Ok(Outcome::Success(BatchResult { moved }))
    })
}

fn lock_destinations(
    tx: &mut Transaction<'_>,
    destinations: &BTreeSet<i64>,
) -> Result<bool, Error> {
    for id in destinations {
        if tx
            .query_opt(
                "SELECT id FROM justobox.mail_folders WHERE id=$1 AND deleted_at IS NULL FOR SHARE",
                &[id],
            )?
            .is_none()
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn lock_messages(
    tx: &mut Transaction<'_>,
    commands: &[MoveCommand],
) -> Result<Outcome<Vec<Placement>>, Error> {
    let mut originals = Vec::with_capacity(commands.len());
    for command in commands {
        let (table, visible) = source(command.id);
        let Some(row) = tx.query_opt(
            &format!("SELECT {STATE_COLUMNS} FROM {table} WHERE id=$1 AND {visible} FOR UPDATE"),
            &[&command.id.local],
        )?
        else {
            return Ok(Outcome::Missing);
        };
        if command
            .revision
            .is_some_and(|revision| revision != row.get::<_, i64>(2))
        {
            return Ok(Outcome::Conflict(
                "A message moved since this action. Refresh and try again.
",
            ));
        }
        originals.push(placement_row(command.id, &row, 0));
    }
    Ok(Outcome::Success(originals))
}

fn update_placement(
    tx: &mut Transaction<'_>,
    command: MoveCommand,
    original: Placement,
) -> Result<MoveResult, Error> {
    let previous = original.folder.clone();
    if previous == command.folder.key() {
        return Ok(MoveResult {
            message: original,
            previous,
        });
    }
    let (table, _) = source(command.id);
    let archived = command.folder != command.id.origin;
    let key = command.folder.override_key();
    let row = tx.query_one(
        &format!(
            "UPDATE {table} SET archived=$2, folder_override=$3, move_revision=move_revision+1
                  WHERE id=$1 RETURNING {STATE_COLUMNS}"
        ),
        &[&command.id.local, &archived, &key],
    )?;
    Ok(MoveResult {
        message: placement_row(command.id, &row, 0),
        previous,
    })
}

pub(super) fn page(
    identity: &Identity,
    folder: Folder,
    position: i64,
) -> Result<Outcome<FolderPage>, Error> {
    let statement = page_statement(folder);
    scoped(identity, |tx| {
        if let Folder::Custom(id) = folder {
            if !lock_destinations(tx, &BTreeSet::from([id]))? {
                return Ok(Outcome::Missing);
            }
        }
        let rows = tx.query(
            &statement,
            &[&(FOLDER_PAGE_SIZE + 1), &position, &folder.override_key()],
        )?;
        Ok(Outcome::Success(FolderPage {
            has_more: rows.len() > FOLDER_PAGE_SIZE as usize,
            messages: rows
                .iter()
                .take(FOLDER_PAGE_SIZE as usize)
                .map(|row| {
                    let origin = if row.get(1) {
                        Folder::Inbox
                    } else {
                        Folder::Sent
                    };
                    placement_row(
                        MessageId {
                            local: row.get(0),
                            origin,
                        },
                        row,
                        2,
                    )
                })
                .collect(),
        }))
    })
}

fn page_statement(folder: Folder) -> String {
    match folder {
        Folder::Inbox => format!(
            "SELECT id, true, {STATE_COLUMNS} FROM justobox.messages
             WHERE NOT archived AND $3::text IS NULL ORDER BY id DESC LIMIT $1 OFFSET $2"
        ),
        Folder::Sent => format!(
            "SELECT id, false, {STATE_COLUMNS} FROM justobox.sent_messages
             WHERE NOT archived AND $3::text IS NULL AND {SENT_VISIBLE} ORDER BY id DESC LIMIT $1 OFFSET $2"
        ),
        _ => format!(
            "SELECT id, received, {STATE_COLUMNS} FROM (
                SELECT id, true AS received, {STATE_COLUMNS}, received_at AS date FROM justobox.messages
                WHERE archived AND folder_override IS NOT DISTINCT FROM $3::text
                UNION ALL
                SELECT id, false, {STATE_COLUMNS}, created_at FROM justobox.sent_messages
                WHERE archived AND folder_override IS NOT DISTINCT FROM $3::text AND {SENT_VISIBLE}
             ) AS copies ORDER BY date DESC, received, id DESC LIMIT $1 OFFSET $2"
        ),
    }
}

pub(super) fn folders(identity: &Identity) -> Result<FolderList, Error> {
    scoped(identity, read_folders)
}

fn read_folders(tx: &mut Transaction<'_>) -> Result<FolderList, Error> {
    let rows = tx.query(
        "SELECT id, name FROM justobox.mail_folders WHERE deleted_at IS NULL ORDER BY lower(name), id",
        &[],
    )?;
    Ok(FolderList {
        deletion: None,
        folders: rows
            .iter()
            .map(|row| CustomFolder {
                folder: Folder::Custom(row.get(0)).key(),
                name: row.get(1),
            })
            .collect(),
    })
}

pub(super) fn create_folder(identity: &Identity, name: &str) -> Result<Outcome<FolderList>, Error> {
    scoped(identity, |tx| {
        lock_folder_management(tx, identity)?;
        if active_folder_count(tx)? >= MAX_CUSTOM_FOLDERS {
            return Ok(Outcome::Conflict(
                "Folder limit reached. Delete an empty folder first.
",
            ));
        }
        let created = tx.execute(
            "INSERT INTO justobox.mail_folders (tenant_id, account_id, name) VALUES ($1,$2,$3)
             ON CONFLICT (tenant_id, account_id, lower(name)) WHERE deleted_at IS NULL DO NOTHING",
            &[&identity.tenant, &identity.account, &name],
        )?;
        if created == 0 {
            return Ok(Outcome::Conflict(
                "A folder with that name already exists.
",
            ));
        }
        Ok(Outcome::Success(read_folders(tx)?))
    })
}

pub(super) fn delete_folder(identity: &Identity, id: i64) -> Result<Outcome<FolderList>, Error> {
    scoped(identity, |tx| {
        lock_folder_management(tx, identity)?;
        if tx.query_opt("SELECT id FROM justobox.mail_folders WHERE id=$1 AND deleted_at IS NULL FOR UPDATE", &[&id])?.is_none() {
            return Ok(Outcome::Missing);
        }
        let contents = tx.query_one(
            &format!("SELECT EXISTS (SELECT 1 FROM justobox.messages WHERE folder_override=$1)
                      OR EXISTS (SELECT 1 FROM justobox.sent_messages WHERE folder_override=$1 AND {SENT_VISIBLE})"),
            &[&Folder::Custom(id).key()],
        )?;
        if contents.get(0) {
            return Ok(Outcome::Conflict(
                "Move messages out before deleting this folder.
",
            ));
        }
        let row = tx.query_one(
            "UPDATE justobox.mail_folders SET deleted_at=clock_timestamp() WHERE id=$1
             RETURNING extract(epoch FROM deleted_at)::text",
            &[&id],
        )?;
        purge_old_tombstones(tx)?;
        let mut list = read_folders(tx)?;
        list.deletion = Some(row.get(0));
        Ok(Outcome::Success(list))
    })
}

pub(super) fn restore_folder(
    identity: &Identity,
    id: i64,
    deletion: &str,
) -> Result<Outcome<FolderList>, Error> {
    scoped(identity, |tx| {
        lock_folder_management(tx, identity)?;
        if active_folder_count(tx)? >= MAX_CUSTOM_FOLDERS {
            return Ok(Outcome::Conflict("Folder limit reached.\n"));
        }
        let restored = tx.execute(
            "UPDATE justobox.mail_folders AS deleted SET deleted_at=NULL
             WHERE deleted.id=$1 AND extract(epoch FROM deleted.deleted_at)::text=$2 AND NOT EXISTS (
                 SELECT 1 FROM justobox.mail_folders AS active
                 WHERE active.deleted_at IS NULL AND lower(active.name)=lower(deleted.name)
             )",
            &[&id, &deletion],
        )?;
        if restored == 0 {
            return Ok(Outcome::Conflict(
                "The folder is unavailable or its name is already in use.\n",
            ));
        }
        Ok(Outcome::Success(read_folders(tx)?))
    })
}

fn active_folder_count(tx: &mut Transaction<'_>) -> Result<i64, Error> {
    let row = tx.query_one(
        "SELECT count(*) FROM justobox.mail_folders WHERE deleted_at IS NULL",
        &[],
    )?;
    Ok(row.get(0))
}

fn lock_folder_management(tx: &mut Transaction<'_>, identity: &Identity) -> Result<(), Error> {
    // Serialize the per-account active and deleted folder limits.
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
        &[&format!(
            "mail-folders:{}:{}",
            identity.tenant, identity.account
        )],
    )?;
    Ok(())
}

fn purge_old_tombstones(tx: &mut Transaction<'_>) -> Result<(), Error> {
    // Folder deletion requires an empty folder, so the tombstones carry no live mail.
    tx.execute(
        "DELETE FROM justobox.mail_folders WHERE id IN (
             SELECT id FROM justobox.mail_folders WHERE deleted_at IS NOT NULL
             ORDER BY deleted_at DESC, id DESC OFFSET $1
         )",
        &[&RETAINED_DELETED_FOLDERS],
    )?;
    Ok(())
}
