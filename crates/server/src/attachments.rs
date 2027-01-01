use base64::{engine::general_purpose::STANDARD, Engine};
use object_store::{path::Path, ObjectStore, PutMode};
use serde::{Deserialize, Serialize};
use std::time::Duration;

mod archive;
mod repository;
pub(crate) use archive::{archive_candidate, read_archive};
pub(crate) use repository::{discard, pin, references, Reference};

const MAX_FILE_BYTES: usize = 25_000_000;
const MAX_FILENAME_BYTES: usize = 255;
pub const MAX_UPLOAD_JSON_BYTES: usize = MAX_FILE_BYTES.div_ceil(3) * 4 + 2048;
const UPLOAD_LIFETIME_SECONDS: i32 = 3600;
const UPLOAD_CLEANUP_GRACE_SECONDS: i32 = 60;
const MAX_STAGED_BYTES: i64 = 50_000_000;
const MAX_STAGED_FILES: i64 = 20;
const MAX_ATTACHMENTS_PER_SEND: usize = 10;
const STORAGE_TIMEOUT: Duration = Duration::from_secs(120);
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(10);
const MAINTENANCE_ACCOUNT_BATCH: i64 = 10;
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(30);

pub(crate) struct File {
    pub reference: Reference,
    pub bytes: Vec<u8>,
}

pub(crate) fn load(
    tenant: i64,
    account: i64,
    references: Vec<Reference>,
) -> Result<Vec<File>, UploadError> {
    // Keep composed messages within the inbox MIME reader's existing bound.
    let total: u64 = references.iter().map(|reference| reference.size).sum();
    if total > MAX_FILE_BYTES as u64 {
        return Err(UploadError::Invalid);
    }
    let store = crate::storage::connect().map_err(|_| UploadError::Unavailable)?;
    storage_runtime()?.block_on(async {
        tokio::time::timeout(STORAGE_TIMEOUT, async {
            let mut files = Vec::with_capacity(references.len());
            for reference in references {
                let key = object_key(tenant, account, &reference.object_token);
                let bytes = verified_bytes(&store, &key, reference.size, &reference.digest).await?;
                files.push(File { reference, bytes });
            }
            Ok(files)
        })
        .await
        .map_err(|_| UploadError::Unavailable)?
    })
}

#[derive(Debug)]
pub enum UploadError {
    Unauthorized,
    Invalid,
    Conflict,
    Quota,
    Unavailable,
}

impl From<postgres::Error> for UploadError {
    fn from(error: postgres::Error) -> Self {
        eprintln!(
            "Attachment database operation failed (SQLSTATE {}).",
            error
                .code()
                .map_or("unavailable", postgres::error::SqlState::code)
        );
        Self::Unavailable
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Upload<'a> {
    tenant_id: &'a str,
    account_id: &'a str,
    filename: String,
    data: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadedAttachment<'a> {
    id: &'a str,
    filename: String,
    size_bytes: usize,
}

pub fn upload<'a>(
    session: &str,
    caller: crate::auth::Identity,
    id: &'a str,
    body: &[u8],
) -> Result<UploadedAttachment<'a>, UploadError> {
    let Upload {
        tenant_id,
        account_id,
        filename,
        data,
    } = serde_json::from_slice(body).map_err(|_| UploadError::Invalid)?;
    if tenant_id != caller.tenant.to_string() || account_id != caller.account.to_string() {
        return Err(UploadError::Conflict);
    }
    if !valid_id(id) || !valid_filename(&filename) || data.len() > MAX_FILE_BYTES.div_ceil(3) * 4 {
        return Err(UploadError::Invalid);
    }
    let bytes = STANDARD.decode(data).map_err(|_| UploadError::Invalid)?;
    if !(1..=MAX_FILE_BYTES).contains(&bytes.len()) {
        return Err(UploadError::Invalid);
    }
    let storage = crate::storage::connect().map_err(|_| UploadError::Unavailable)?;
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let token = crate::browser_auth::random_token().map_err(|_| UploadError::Unavailable)?;
    let reservation =
        repository::reserve(session, id, &filename, bytes.len(), digest.as_ref(), token)?;
    if (caller.tenant, caller.account) != (reservation.tenant, reservation.account) {
        return Err(UploadError::Unauthorized);
    }
    let size_bytes = bytes.len();
    if !reservation.finalized {
        let key = object_key(
            reservation.tenant,
            reservation.account,
            &reservation.object_token,
        );
        store_file(&storage, &key, bytes, digest.as_ref())?;
        repository::finalize(session, id, &reservation)?;
    }
    Ok(UploadedAttachment {
        id,
        filename,
        size_bytes,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Limits {
    max_file_bytes: usize,
    max_files: usize,
    max_staged_files: i64,
    upload_lifetime_seconds: i32,
}

pub(crate) fn limits() -> Option<Limits> {
    crate::configuration::S3::load().ok().map(|_| Limits {
        max_file_bytes: MAX_FILE_BYTES,
        max_files: MAX_ATTACHMENTS_PER_SEND,
        max_staged_files: MAX_STAGED_FILES,
        upload_lifetime_seconds: UPLOAD_LIFETIME_SECONDS,
    })
}

fn object_key(tenant: i64, account: i64, token: &str) -> Path {
    Path::from(format!("outbound/{tenant}/{account}/{token}"))
}

pub fn start_maintenance() -> std::io::Result<()> {
    let Ok(store) = crate::storage::connect() else {
        return Ok(());
    };
    let runtime = storage_runtime()
        .map_err(|_| std::io::Error::other("Attachment maintenance runtime failed"))?;
    std::thread::Builder::new()
        .name("attachment-maintenance".into())
        .spawn(move || {
            let mut cursor = (0, 0);
            loop {
                match maintenance_page(&store, &runtime, cursor) {
                    Ok(Some(next)) => cursor = next,
                    _ => {
                        cursor = (0, 0);
                        std::thread::sleep(MAINTENANCE_INTERVAL);
                    }
                }
            }
        })?;
    Ok(())
}

fn maintenance_page(
    store: &dyn ObjectStore,
    runtime: &tokio::runtime::Runtime,
    cursor: (i64, i64),
) -> Result<Option<(i64, i64)>, UploadError> {
    let accounts = repository::maintenance_accounts(cursor, MAINTENANCE_ACCOUNT_BATCH)?;
    let next = accounts
        .last()
        .filter(|_| accounts.len() == MAINTENANCE_ACCOUNT_BATCH as usize)
        .map(|owner| (owner.tenant, owner.account));
    for owner in accounts {
        if cleanup_expired(store, runtime, owner).is_err() {
            eprintln!("Expired attachment cleanup will retry.");
        }
        if archive::archive_pending(store, runtime, owner).is_err() {
            eprintln!("Message archive unavailable. Original mail is still in PostgreSQL.");
        }
    }
    Ok(next)
}

fn cleanup_expired(
    store: &dyn ObjectStore,
    runtime: &tokio::runtime::Runtime,
    owner: repository::Owner,
) -> Result<(), UploadError> {
    let tokens = repository::expired(owner)?;
    if tokens.is_empty() {
        return Ok(());
    }
    let deleted = runtime.block_on(async {
        let mut deleted = Vec::new();
        let _ = tokio::time::timeout(CLEANUP_TIMEOUT, async {
            for token in &tokens {
                let result = store
                    .delete(&object_key(owner.tenant, owner.account, token))
                    .await;
                if matches!(result, Ok(()) | Err(object_store::Error::NotFound { .. })) {
                    deleted.push(token.as_str());
                }
            }
        })
        .await;
        deleted
    });
    repository::remove_expired(owner, &deleted)?;
    if deleted.len() != tokens.len() {
        return Err(UploadError::Unavailable);
    }
    Ok(())
}

pub(crate) fn valid_selection(ids: &[String]) -> bool {
    ids.len() <= MAX_ATTACHMENTS_PER_SEND
        && ids
            .iter()
            .enumerate()
            .all(|(index, id)| valid_id(id) && !ids[..index].contains(id))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn valid_discard(selected: &[String], discarded: &[String]) -> bool {
    discarded.len() <= MAX_STAGED_FILES as usize
        && discarded
            .iter()
            .all(|id| valid_id(id) && !selected.contains(id))
}

fn valid_filename(filename: &str) -> bool {
    !filename.trim().is_empty()
        && filename.len() <= MAX_FILENAME_BYTES
        && !filename.contains(['/', '\\'])
        && !filename.chars().any(char::is_control)
        && !matches!(filename, "." | "..")
}

fn store_file(
    store: &dyn ObjectStore,
    key: &Path,
    bytes: Vec<u8>,
    digest: &[u8],
) -> Result<(), UploadError> {
    let runtime = storage_runtime()?;
    runtime.block_on(async {
        tokio::time::timeout(STORAGE_TIMEOUT, put_or_verify(store, key, bytes, digest))
            .await
            .map_err(|_| UploadError::Unavailable)?
    })
}

fn storage_runtime() -> Result<tokio::runtime::Runtime, UploadError> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| UploadError::Unavailable)
}

async fn put_or_verify(
    store: &dyn ObjectStore,
    key: &Path,
    bytes: Vec<u8>,
    digest: &[u8],
) -> Result<(), UploadError> {
    let size = bytes.len() as u64;
    match store
        .put_opts(key, bytes.into(), PutMode::Create.into())
        .await
    {
        Ok(_) | Err(object_store::Error::AlreadyExists { .. }) => {
            verified_bytes(store, key, size, digest).await.map(|_| ())
        }
        Err(_) => {
            eprintln!("Attachment object creation failed.");
            Err(UploadError::Unavailable)
        }
    }
}

async fn verified_bytes(
    store: &dyn ObjectStore,
    key: &Path,
    size: u64,
    digest: &[u8],
) -> Result<Vec<u8>, UploadError> {
    let existing = store
        .get_range(key, 0..size + 1)
        .await
        .map_err(|_| UploadError::Unavailable)?;
    if existing.len() as u64 != size
        || ring::digest::digest(&ring::digest::SHA256, &existing).as_ref() != digest
    {
        return Err(UploadError::Conflict);
    }
    Ok(existing.to_vec())
}
