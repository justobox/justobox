mod repository;

use crate::http::{account_response, Request, Response};
use justobox_server::{auth::Identity, payload::Object};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MESSAGES: &str = "/api/v1/mail/messages";

const FOLDER_PAGE_SIZE: i64 = 25;
const MAX_FOLDER_POSITION: i64 = 10_000;
const MAX_MOVE_BATCH: usize = 25;
const MAX_FOLDER_NAME: usize = 80;
const MAX_CUSTOM_FOLDERS: i64 = 100;
const RETAINED_DELETED_FOLDERS: i64 = 100;
const RAW_PREVIEW_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Folder {
    Inbox,
    Sent,
    Archive,
    Spam,
    Trash,
    Custom(i64),
}

impl Folder {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "inbox" => Some(Self::Inbox),
            "sent" => Some(Self::Sent),
            "archive" => Some(Self::Archive),
            "spam" => Some(Self::Spam),
            "trash" => Some(Self::Trash),
            name => Some(Self::Custom(local_number(name.strip_prefix("folder-")?)?)),
        }
    }

    fn key(self) -> String {
        match self {
            Self::Inbox => "inbox".into(),
            Self::Sent => "sent".into(),
            Self::Archive => "archive".into(),
            Self::Spam => "spam".into(),
            Self::Trash => "trash".into(),
            Self::Custom(id) => format!("folder-{id}"),
        }
    }

    fn override_key(self) -> Option<String> {
        matches!(self, Self::Spam | Self::Trash | Self::Custom(_)).then(|| self.key())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MessageId {
    // The browser ID's low bit distinguishes received and submitted copies.
    origin: Folder,
    local: i64,
}

impl MessageId {
    fn parse(value: &str) -> Option<Self> {
        let value = decimal(value)?;
        Some(Self {
            local: i64::try_from(value.div_ceil(2)).ok()?,
            origin: if value % 2 == 0 {
                Folder::Sent
            } else {
                Folder::Inbox
            },
        })
    }

    fn encode(self) -> String {
        (self.local as u64 * 2 - u64::from(self.origin == Folder::Inbox)).to_string()
    }
}

fn decimal(value: &str) -> Option<u64> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == value)
}

fn local_number(value: &str) -> Option<i64> {
    i64::try_from(decimal(value)?).ok()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Placement {
    id: String,
    local_id: String,
    origin: String,
    folder: String,
    revision: String,
    read: bool,
}

impl Placement {
    fn new(id: MessageId, folder: Folder, revision: i64, read: bool) -> Self {
        Self {
            id: id.encode(),
            local_id: id.local.to_string(),
            origin: id.origin.key(),
            folder: folder.key(),
            revision: revision.to_string(),
            read,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderPage {
    messages: Vec<Placement>,
    has_more: bool,
}

#[derive(Serialize)]
struct CustomFolder {
    folder: String,
    name: String,
}

#[derive(Serialize)]
struct FolderList {
    folders: Vec<CustomFolder>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deletion: Option<String>,
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "lowercase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum FolderAction {
    Create {
        name: String,
        tenant_id: String,
        account_id: String,
    },
    Delete {
        folder: String,
    },
    Restore {
        folder: String,
        deletion: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    id: String,
    folder: String,
    revision: Option<String>,
}

struct MoveCommand {
    id: MessageId,
    folder: Folder,
    revision: Option<i64>,
}

impl Move {
    fn command(self) -> Option<MoveCommand> {
        let id = MessageId::parse(&self.id)?;
        let folder = Folder::parse(&self.folder)?;
        if matches!(folder, Folder::Inbox | Folder::Sent) && folder != id.origin {
            return None;
        }
        let revision = match self.revision.as_deref() {
            None => None,
            Some("0") => Some(0),
            Some(value) => Some(local_number(value)?),
        };
        Some(MoveCommand {
            id,
            folder,
            revision,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchMove {
    moves: Vec<Object<Move>>,
}

#[derive(Serialize)]
struct MoveResult {
    message: Placement,
    previous: String,
}

#[derive(Serialize)]
struct BatchResult {
    moved: Vec<MoveResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadFlag {
    id: String,
    read: bool,
}

#[derive(Serialize)]
struct RawSource {
    source: String,
    truncated: bool,
}

enum Outcome<T> {
    Success(T),
    Missing,
    Conflict(&'static str),
}

pub fn is_mail_page(path: &str) -> bool {
    matches!(path, "/mail" | "/mail/security")
        || path
            .strip_prefix("/mail/")
            .and_then(Folder::parse)
            .is_some()
        || path
            .strip_prefix("/mail/message/")
            .and_then(MessageId::parse)
            .is_some()
}

pub fn get(request: &Request) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    if request.path == "/mail-data/folders" {
        return respond(
            &identity,
            repository::folders(&identity).map(Outcome::Success),
        );
    }
    if let Some(id) = request
        .path
        .strip_prefix("/mail-data/message/")
        .and_then(MessageId::parse)
    {
        return respond(&identity, repository::placement(&identity, id));
    }
    let Some((folder, position)) = page_request(&request.path) else {
        return not_found();
    };
    respond(&identity, repository::page(&identity, folder, position))
}

pub fn get_messages(request: &Request) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    let Some(suffix) = request.path.strip_prefix(MESSAGES) else {
        return not_found();
    };
    if suffix.is_empty() || suffix.starts_with('?') {
        return match inbox_position(suffix) {
            Some(position) => respond(
                &identity,
                repository::page(&identity, Folder::Inbox, position),
            ),
            None => Response::text(
                "400 Bad Request",
                "Invalid inbox position.
",
            ),
        };
    }
    match suffix
        .strip_prefix('/')
        .and_then(|path| path.split_once('/'))
    {
        Some((id, kind)) => message_content(&identity, MessageId::parse(id), kind),
        None => not_found(),
    }
}

fn message_content(identity: &Identity, id: Option<MessageId>, kind: &str) -> Response {
    match (id, kind) {
        (Some(id), "body") if id.origin == Folder::Inbox => {
            crate::content::read_body(id.local, identity)
        }
        (Some(id), "raw") => raw_source(identity, id),
        (Some(id), "raw-download") => raw_download(identity, id),
        _ => not_found(),
    }
}

fn raw_source(identity: &Identity, id: MessageId) -> Response {
    let result = load_source(identity, id, RAW_PREVIEW_BYTES).map(|value| match value {
        Some(bytes) => Outcome::Success(RawSource {
            source: String::from_utf8_lossy(&bytes[..bytes.len().min(RAW_PREVIEW_BYTES)])
                .into_owned(),
            truncated: bytes.len() > RAW_PREVIEW_BYTES,
        }),
        None => Outcome::Missing,
    });
    respond(identity, result)
}

fn raw_download(identity: &Identity, id: MessageId) -> Response {
    match load_source(identity, id, justobox_server::mime::MAX_RAW_BYTES) {
        Ok(Some(bytes)) => Response::download(bytes),
        Ok(None) => not_found(),
        Err(_) => unavailable(),
    }
}

fn load_source(
    identity: &Identity,
    id: MessageId,
    limit: usize,
) -> Result<Option<Vec<u8>>, justobox_server::mailbox::Error> {
    if id.origin == Folder::Inbox {
        crate::content::load_bounded(identity, id.local, limit)
    } else {
        justobox_server::mail_submission::sent::load(identity.tenant, identity.account, id.local)
    }
}

fn inbox_position(suffix: &str) -> Option<i64> {
    if matches!(suffix, "" | "?position=0") {
        return Some(0);
    }
    let position = local_number(suffix.strip_prefix("?position=")?)?;
    (position <= MAX_FOLDER_POSITION).then_some(position)
}

fn page_request(path: &str) -> Option<(Folder, i64)> {
    let resource = path.strip_prefix("/mail-data/")?;
    let (name, position) = match resource.split_once('/') {
        Some((name, position)) => (name, local_number(position)?),
        None => (resource, 0),
    };
    (position <= MAX_FOLDER_POSITION).then_some((Folder::parse(name)?, position))
}

pub fn post(request: &Request, body: &[u8]) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    match request.path.as_str() {
        "/mail-data/move" => legacy_move(&identity, body),
        "/mail-data/moves" => batch_move(&identity, body),
        "/mail-data/read" => set_read(&identity, body),
        "/mail-data/folders" => folder_action(&identity, body),
        _ => not_found(),
    }
}

fn decode<T: serde::de::DeserializeOwned>(body: &[u8]) -> Option<T> {
    let Object(value) = serde_json::from_slice::<Object<T>>(body).ok()?;
    Some(value)
}

fn legacy_move(identity: &Identity, body: &[u8]) -> Response {
    let Some(command) = decode::<Move>(body).and_then(Move::command) else {
        return invalid_move();
    };
    if command.folder != Folder::Archive && command.folder != command.id.origin {
        return invalid_move();
    }
    let result =
        repository::move_to(identity, vec![command], BTreeSet::new()).map(|result| match result {
            Outcome::Success(mut batch) => Outcome::Success(batch.moved.remove(0).message),
            Outcome::Missing => Outcome::Missing,
            Outcome::Conflict(message) => Outcome::Conflict(message),
        });
    respond(identity, result)
}

fn batch_move(identity: &Identity, body: &[u8]) -> Response {
    let Some(batch) =
        decode::<BatchMove>(body).filter(|batch| (1..=MAX_MOVE_BATCH).contains(&batch.moves.len()))
    else {
        return invalid_move();
    };
    let Some(mut commands) = batch
        .moves
        .into_iter()
        .map(|Object(operation)| operation.command())
        .collect::<Option<Vec<_>>>()
    else {
        return invalid_move();
    };
    commands.sort_unstable_by_key(|command| command.id);
    if commands.windows(2).any(|pair| pair[0].id == pair[1].id) {
        return invalid_move();
    }
    let destinations = commands
        .iter()
        .filter_map(|command| match command.folder {
            Folder::Custom(id) => Some(id),
            _ => None,
        })
        .collect();
    respond(
        identity,
        repository::move_to(identity, commands, destinations),
    )
}

fn set_read(identity: &Identity, body: &[u8]) -> Response {
    let Some((id, read)) =
        decode::<ReadFlag>(body).and_then(|flag| Some((MessageId::parse(&flag.id)?, flag.read)))
    else {
        return Response::text(
            "400 Bad Request",
            "Choose a message to update.
",
        );
    };
    respond(identity, repository::set_read(identity, id, read))
}

fn folder_action(identity: &Identity, body: &[u8]) -> Response {
    match decode::<FolderAction>(body) {
        Some(FolderAction::Create {
            name,
            tenant_id,
            account_id,
        }) => {
            if local_number(&tenant_id) != Some(identity.tenant)
                || local_number(&account_id) != Some(identity.account)
            {
                return Response::text(
                    "409 Conflict",
                    "The signed-in account changed. Reload mail before creating a folder.\n",
                );
            }
            create_folder(identity, &name)
        }
        Some(FolderAction::Delete { folder }) => match Folder::parse(&folder) {
            Some(Folder::Custom(id)) => respond(identity, repository::delete_folder(identity, id)),
            _ => Response::text(
                "400 Bad Request",
                "Choose a custom folder.
",
            ),
        },
        Some(FolderAction::Restore { folder, deletion }) => match Folder::parse(&folder) {
            Some(Folder::Custom(id)) => respond(
                identity,
                repository::restore_folder(identity, id, &deletion),
            ),
            _ => Response::text("400 Bad Request", "Choose a custom folder.\n"),
        },
        None => Response::text(
            "400 Bad Request",
            "Choose a folder action.
",
        ),
    }
}

fn create_folder(identity: &Identity, name: &str) -> Response {
    let name = name.trim();
    if !(1..=MAX_FOLDER_NAME).contains(&name.chars().count()) || name.chars().any(char::is_control)
    {
        return Response::text(
            "400 Bad Request",
            "Use a folder name of 1 to 80 characters.
",
        );
    }
    if ["inbox", "sent", "archive", "spam", "trash", "security"]
        .iter()
        .any(|label| name.eq_ignore_ascii_case(label))
    {
        return Response::text(
            "400 Bad Request",
            "Choose a name distinct from the built-in folders.
",
        );
    }
    respond(identity, repository::create_folder(identity, name))
}

fn respond<T: Serialize>(
    identity: &Identity,
    result: Result<Outcome<T>, justobox_server::mailbox::Error>,
) -> Response {
    match result {
        Ok(Outcome::Success(value)) => account_response(identity, value),
        Ok(Outcome::Missing) => not_found(),
        Ok(Outcome::Conflict(message)) => Response::text("409 Conflict", message),
        Err(_) => Response::text(
            "503 Service Unavailable",
            "Mail unavailable. Please retry.
",
        ),
    }
}

fn invalid_move() -> Response {
    Response::text(
        "400 Bad Request",
        "Choose distinct messages and an available destination for each.
",
    )
}

fn not_found() -> Response {
    Response::text(
        "404 Not Found",
        "Mail resource unavailable.
",
    )
}

fn unavailable() -> Response {
    Response::text(
        "503 Service Unavailable",
        "Mail unavailable. Please retry.\n",
    )
}
