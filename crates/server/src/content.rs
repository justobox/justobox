use crate::http::Response;
use julim_server::{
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

pub fn read(path: &str, authorization: Option<&str>) -> Response {
    let Some(token) = auth::bearer(authorization) else {
        return unauthorized();
    };
    let identity = match auth::authenticate(token) {
        Ok(Some(identity)) => identity,
        Ok(None) => return unauthorized(),
        Err(_) => return unavailable(),
    };
    let Some(target) = target(path) else {
        return not_found();
    };
    let id = match target {
        Target::Body(id) | Target::Attachment(id, _) => id,
    };
    let bytes = match load(&identity, id) {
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

fn load(
    identity: &auth::Identity,
    id: i64,
) -> Result<Option<Vec<u8>>, julim_server::mailbox::Error> {
    let client = database::connect("julim_runtime", "julim-content")?;
    Store::new(client).read_bounded(
        Mailbox::new(identity.tenant, identity.account),
        id,
        MAX_RAW_BYTES,
    )
}

fn unauthorized() -> Response {
    Response::text("401 Unauthorized", "unauthorized\n")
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
