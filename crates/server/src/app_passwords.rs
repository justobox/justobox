mod repository;

use crate::http::{Request, Response};
use justobox_server::{auth::Identity, browser_auth, configuration::Origin, payload::Object};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

const MAX_NAME_CHARS: usize = 80;
pub const PATH: &str = "/settings-data/app-passwords";
pub const REVOKE: &str = "/settings-data/app-passwords/revoke";
pub const RESTORE: &str = "/settings-data/app-passwords/restore";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Undo {
    id: String,
    revision: String,
}

#[derive(Serialize)]
struct Password {
    id: String,
    name: String,
}

#[derive(Serialize)]
struct Issued {
    id: String,
    secret: String,
}

pub fn get(request: &Request) -> Response {
    match session(request) {
        Ok(identity) => match repository::list(&identity) {
            Ok(passwords) => Response::json(passwords),
            Err(_) => unavailable(),
        },
        Err(response) => response,
    }
}

pub fn post(request: &Request, origin: &Origin, body: &[u8]) -> Response {
    if !origin.allows_setup() {
        return Response::text(
            "403 Forbidden",
            "App password changes require HTTPS or a loopback browser origin.\n",
        );
    }
    let identity = match session(request) {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    if request.path == PATH {
        return create(&identity, body);
    }
    if request.path == RESTORE {
        return restore(&identity, body);
    }
    let Some(id) = decode::<Change>(body).and_then(|change| change.id.parse::<i64>().ok()) else {
        return invalid();
    };
    match repository::revoke(&identity, id) {
        Ok(Some(revision)) => Response::json(Undo {
            id: id.to_string(),
            revision: revision.to_string(),
        }),
        Ok(None) => missing(),
        Err(_) => unavailable(),
    }
}

fn restore(identity: &Identity, body: &[u8]) -> Response {
    let Some(undo) = decode::<Undo>(body) else {
        return invalid();
    };
    let (Ok(id), Ok(revision)) = (undo.id.parse(), undo.revision.parse()) else {
        return invalid();
    };
    match repository::restore(identity, id, revision) {
        Ok(true) => Response::text("204 No Content", ""),
        Ok(false) => missing(),
        Err(_) => unavailable(),
    }
}

fn missing() -> Response {
    Response::text("404 Not Found", "app password unavailable\n")
}

fn create(identity: &Identity, body: &[u8]) -> Response {
    let Some(input) = decode::<Create>(body) else {
        return invalid();
    };
    let name = input.name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return invalid();
    }
    let Ok(secret) = browser_auth::random_token() else {
        return unavailable();
    };
    let hash = ring::digest::digest(&ring::digest::SHA256, secret.as_bytes());
    match repository::create(identity, name, hash.as_ref()) {
        Ok(Some(id)) => Response::json_status(
            "201 Created",
            Issued {
                id: id.to_string(),
                secret,
            },
        ),
        Ok(None) => Response::text(
            "409 Conflict",
            "app password limit reached; revoke a password and retry after the recovery window\n",
        ),
        Err(_) => unavailable(),
    }
}

fn session(request: &Request) -> Result<Identity, Response> {
    if request.session.is_none() {
        return Err(Response::text("401 Unauthorized", "sign in first\n"));
    }
    let identity = request.identity()?;
    if request
        .fields
        .get("x-justobox-account-scope")
        .is_some_and(|scope| *scope != format!("{}/{}", identity.tenant, identity.account))
    {
        return Err(Response::text(
            "409 Conflict",
            "Account changed. Reload before managing app passwords.\n",
        ));
    }
    Ok(identity)
}

fn decode<T: DeserializeOwned>(body: &[u8]) -> Option<T> {
    justobox_server::payload::validate_json(body).ok()?;
    serde_json::from_slice::<Object<T>>(body)
        .ok()
        .map(|Object(input)| input)
}

fn invalid() -> Response {
    Response::text("400 Bad Request", "invalid app password request\n")
}

fn unavailable() -> Response {
    Response::text("503 Service Unavailable", "unavailable\n")
}
