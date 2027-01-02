use crate::http::Response;
use justobox_server::{
    auth, database,
    mailbox::{Mailbox, Store},
    mime::{Content, MAX_RAW_BYTES},
};

enum Target {
    Body(i64),
    Attachment(i64, u32),
}

fn target(path: &str) -> Option<Target> {
    let parts: Vec<_> = path.split('/').collect();
    let parse_id = |id: &str| {
        id.parse::<i64>()
            .ok()
            .filter(|n| *n > 0 && n.to_string() == id)
    };
    match parts.as_slice() {
        ["", "messages", id, "body"] => Some(Target::Body(parse_id(id)?)),
        ["", "messages", id, "attachments", part] => {
            let part_id = part
                .parse::<u32>()
                .ok()
                .filter(|n| n.to_string() == *part)?;
            Some(Target::Attachment(parse_id(id)?, part_id))
        }
        _ => None,
    }
}

pub fn read(path: &str, identity: &auth::Identity) -> Response {
    let Some(target) = target(path) else {
        return not_found();
    };
    read_target(target, identity)
}

pub fn read_body(id: i64, identity: &auth::Identity) -> Response {
    read_target(Target::Body(id), identity)
}

fn read_target(target: Target, identity: &auth::Identity) -> Response {
    let id = match target {
        Target::Body(id) | Target::Attachment(id, _) => id,
    };
    let bytes = match load_bounded(identity, id, MAX_RAW_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return not_found(),
        Err(_) => return unavailable(),
    };
    let Ok(content) = Content::parse(&bytes) else {
        return unsupported();
    };
    match target {
        Target::Body(id) => content
            .body(id)
            .map(Response::json)
            .unwrap_or_else(|_| unsupported()),
        Target::Attachment(_, part) if content.has_attachment(part) => content
            .attachment(part)
            .map(Response::download)
            .unwrap_or_else(|_| unsupported()),
        _ => not_found(),
    }
}

pub(crate) fn load_bounded(
    identity: &auth::Identity,
    id: i64,
    limit: usize,
) -> Result<Option<Vec<u8>>, justobox_server::mailbox::Error> {
    let client = database::connect(database::Role::Runtime, database::Application::Content)?;
    Store::new(client).read_bounded(Mailbox::new(identity.tenant, identity.account), id, limit)
}

fn unavailable() -> Response {
    Response::text("503 Service Unavailable", "unavailable\n")
}
fn not_found() -> Response {
    Response::text("404 Not Found", "not found\n")
}
fn unsupported() -> Response {
    Response::text("422 Unprocessable Content", "unsupported message\n")
}
