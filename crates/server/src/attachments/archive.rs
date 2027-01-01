use super::{
    put_or_verify, repository, storage_runtime, verified_bytes, UploadError, STORAGE_TIMEOUT,
};
use crate::{
    mailbox::{Error, Mailbox},
    mime::Content,
};
use object_store::{path::Path, ObjectStore};
use std::fmt::Write;

const ARCHIVE_BATCH_SIZE: i64 = 1;

pub(crate) fn archive_candidate(raw: &[u8]) -> bool {
    Content::parse(raw).is_ok_and(|content| content.has_files())
}

pub(super) fn archive_pending(
    store: &dyn ObjectStore,
    runtime: &tokio::runtime::Runtime,
    owner: repository::Owner,
) -> Result<(), UploadError> {
    let mailbox = Mailbox::new(owner.tenant, owner.account);
    let mut result = Ok(());
    for pending in repository::pending_messages(owner, ARCHIVE_BATCH_SIZE)? {
        if let Err(error) = archive(store, runtime, mailbox, pending) {
            result = Err(error);
        }
    }
    result
}

fn archive(
    store: &dyn ObjectStore,
    runtime: &tokio::runtime::Runtime,
    mailbox: Mailbox,
    pending: repository::PendingMessage,
) -> Result<(), UploadError> {
    let digest = ring::digest::digest(&ring::digest::SHA256, &pending.raw);
    let size = pending.raw.len() as i32;
    let key = message_key(mailbox, pending.id, digest.as_ref());
    runtime.block_on(async {
        tokio::time::timeout(
            STORAGE_TIMEOUT,
            put_or_verify(store, &key, pending.raw, digest.as_ref()),
        )
        .await
        .map_err(|_| UploadError::Unavailable)?
    })?;
    repository::mark_archived(mailbox, pending.id, size, digest.as_ref())
}

pub(crate) fn read_archive(
    mailbox: Mailbox,
    id: i64,
    size: u64,
    digest: &[u8],
) -> Result<Vec<u8>, Error> {
    let store = crate::storage::connect()?;
    let runtime = storage_runtime().map_err(|_| "Object storage runtime unavailable")?;
    let key = message_key(mailbox, id, digest);
    runtime.block_on(async {
        tokio::time::timeout(STORAGE_TIMEOUT, verified_bytes(&store, &key, size, digest))
            .await
            .map_err(|_| "Message object read timed out")?
            .map_err(|_| "Message object unavailable or damaged".into())
    })
}

fn message_key(mailbox: Mailbox, id: i64, digest: &[u8]) -> Path {
    let mut path = format!("mailbox/{}/{}/{id}/", mailbox.tenant, mailbox.account);
    for byte in digest {
        let _ = write!(path, "{byte:02x}");
    }
    Path::from(path)
}
