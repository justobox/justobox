mod repository;

use crate::http::{account_response, Request, Response};
use justobox_server::payload::Object;
use serde::{Deserialize, Serialize};

pub const MESSAGES: &str = "/api/v1/mail/messages";

const FOLDER_PAGE_SIZE: i64 = 25;
const MAX_FOLDER_POSITION: i64 = 10_000;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Folder {
    Inbox,
    Sent,
    Archive,
}

// Keep the existing storage keys and protocol IDs. The browser ID uses the low
// bit to distinguish received and submitted copies, independently of placement.
#[derive(Clone, Copy)]
struct MessageId {
    local: i64,
    origin: Folder,
}

impl MessageId {
    fn parse(value: &str) -> Option<Self> {
        let value = positive_decimal(value)?;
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

fn positive_decimal(value: &str) -> Option<u64> {
    value
        .parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == value)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Placement {
    id: String,
    local_id: String,
    origin: Folder,
    folder: Folder,
}

impl Placement {
    fn new(id: MessageId, archived: bool) -> Self {
        Self {
            id: id.encode(),
            local_id: id.local.to_string(),
            origin: id.origin,
            folder: if archived { Folder::Archive } else { id.origin },
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FolderPage {
    messages: Vec<Placement>,
    has_more: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    id: String,
    folder: Folder,
}

pub fn is_mail_page(path: &str) -> bool {
    matches!(
        path,
        "/mail" | "/mail/inbox" | "/mail/sent" | "/mail/archive" | "/mail/security"
    ) || path
        .strip_prefix("/mail/message/")
        .and_then(MessageId::parse)
        .is_some()
}

pub fn get(request: &Request) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    if let Some(id) = request
        .path
        .strip_prefix("/mail-data/message/")
        .and_then(MessageId::parse)
    {
        return match repository::placement(&identity, id) {
            Ok(Some(placement)) => account_response(&identity, placement),
            Ok(None) => not_found(),
            Err(_) => unavailable(),
        };
    }
    let Some((folder, position)) = page_request(&request.path) else {
        return not_found();
    };
    page(&identity, folder, position)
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
            Some(position) => page(&identity, Folder::Inbox, position),
            None => Response::text("400 Bad Request", "Invalid inbox position.\n"),
        };
    }
    let id = suffix
        .strip_prefix('/')
        .and_then(|path| path.strip_suffix("/body"))
        .and_then(MessageId::parse)
        .filter(|id| id.origin == Folder::Inbox);
    match id {
        Some(id) => crate::content::read_body(id.local, &identity),
        None => not_found(),
    }
}

fn inbox_position(suffix: &str) -> Option<i64> {
    if matches!(suffix, "" | "?position=0") {
        return Some(0);
    }
    let position = positive_decimal(suffix.strip_prefix("?position=")?)?;
    let position = i64::try_from(position).ok()?;
    (position <= MAX_FOLDER_POSITION).then_some(position)
}

fn page(identity: &justobox_server::auth::Identity, folder: Folder, position: i64) -> Response {
    match repository::page(identity, folder, position) {
        Ok(page) => account_response(identity, page),
        Err(_) => unavailable(),
    }
}

fn page_request(path: &str) -> Option<(Folder, i64)> {
    let resource = path.strip_prefix("/mail-data/")?;
    let (name, position) = match resource.split_once('/') {
        Some((name, position)) => (name, i64::try_from(positive_decimal(position)?).ok()?),
        None => (resource, 0),
    };
    let folder = match name {
        "inbox" => Folder::Inbox,
        "archive" => Folder::Archive,
        _ => return None,
    };
    (position <= MAX_FOLDER_POSITION).then_some((folder, position))
}

pub fn move_message(request: &Request, body: &[u8]) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    let Ok(Object(operation)) = serde_json::from_slice::<Object<Move>>(body) else {
        return invalid_move();
    };
    let Some(id) = MessageId::parse(&operation.id) else {
        return invalid_move();
    };
    if operation.folder != Folder::Archive && operation.folder != id.origin {
        return invalid_move();
    }
    match repository::set_archived(&identity, id, operation.folder == Folder::Archive) {
        Ok(Some(placement)) => account_response(&identity, placement),
        Ok(None) => not_found(),
        Err(_) => unavailable(),
    }
}

fn invalid_move() -> Response {
    Response::text(
        "400 Bad Request",
        "Choose Archive or the original folder.\n",
    )
}

fn not_found() -> Response {
    Response::text("404 Not Found", "Message unavailable.\n")
}

fn unavailable() -> Response {
    Response::text(
        "503 Service Unavailable",
        "Mail unavailable. Please retry.\n",
    )
}
