use crate::http::{read_body, Request, Response};
use crate::web_connection::Connection;
use justobox_server::{
    browser_auth::{self, LoginFailure},
    configuration::Origin,
    mailbox::Error,
    payload::{validate_json, Object},
};

pub(crate) fn same_origin(request: &Request, origin: &Origin) -> bool {
    request
        .fields
        .get("origin")
        .is_some_and(|value| origin.matches(value))
}

pub(crate) fn forbidden(origin: &Origin) -> Response {
    Response::text(
        "403 Forbidden",
        &format!("Open {}/ to use this inbox.\n", origin.as_str()),
    )
}

pub(crate) fn idempotency_key(request: &Request) -> Option<&str> {
    request
        .fields
        .get("idempotency-key")
        .map(String::as_str)
        .filter(|key| {
            key.len() == 32
                && key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}
fn bad_request() -> Response {
    Response::text("400 Bad Request", "bad request\n")
}
fn unavailable() -> Response {
    Response::text("503 Service Unavailable", "unavailable\n")
}
fn unauthorized() -> Response {
    Response::text("401 Unauthorized", "unauthorized\n")
}

pub(crate) fn session_cookie(header: Option<&str>) -> Result<Option<String>, Error> {
    let mut found = None;
    for cookie in header.unwrap_or_default().split(';') {
        let Some((name, value)) = cookie.trim().split_once('=') else {
            continue;
        };
        if name != "justobox_session" {
            continue;
        }
        if found.is_some()
            || value.len() != 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("invalid session cookie".into());
        }
        found = Some(value.to_string());
    }
    Ok(found)
}

fn cookie(token: &str, clear: bool, origin: &Origin) -> String {
    let age = if clear { 0 } else { 180 * 24 * 60 * 60 };
    let secure = if origin.is_secure() { "; Secure" } else { "" };
    format!("justobox_session={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{secure}")
}

pub(crate) fn accepts_post(path: &str) -> bool {
    matches!(
        path,
        "/session"
            | "/session/logout"
            | "/sessions/revoke"
            | "/setup"
            | "/setup/dns"
            | "/admin/invites"
            | "/invite/preview"
            | "/invite/redeem"
            | "/mail-data/move"
            | "/mail-data/moves"
            | "/mail-data/read"
            | "/mail-data/folders"
            | crate::app_passwords::PATH
            | crate::app_passwords::REVOKE
            | crate::app_passwords::RESTORE
    )
}

pub(crate) fn post(stream: &mut Connection, request: &Request, origin: &Origin) -> Response {
    if !same_origin(request, origin) {
        return forbidden(origin);
    }
    if matches!(
        request.path.as_str(),
        "/setup" | "/admin/invites" | "/invite/preview" | "/invite/redeem"
    ) && !origin.allows_setup()
    {
        return Response::text(
            "403 Forbidden",
            "Account setup requires HTTPS or a loopback browser origin.\n",
        );
    }
    if request.length > 4096 {
        return Response::text("413 Content Too Large", "request too large\n");
    }
    if request.content_type.as_deref() != Some("application/json") {
        return Response::text("415 Unsupported Media Type", "expected application/json\n");
    }
    let Ok(body) = read_body(stream, request.length) else {
        return bad_request();
    };
    match request.path.as_str() {
        "/setup" => register(&body),
        "/admin/invites" => crate::account_invites::issue(request, origin, &body),
        "/invite/preview" => crate::account_invites::preview(&body),
        "/invite/redeem" => crate::account_invites::redeem(&body),
        "/setup/dns" => dns_guidance(&body),
        crate::app_passwords::PATH
        | crate::app_passwords::REVOKE
        | crate::app_passwords::RESTORE => crate::app_passwords::post(request, origin, &body),
        path if path.starts_with("/mail-data/") => crate::mail_folders::post(request, &body),
        _ => account_post(stream, request, origin, &body),
    }
}

fn account_post(stream: &Connection, request: &Request, origin: &Origin, body: &[u8]) -> Response {
    let agent: String = request
        .fields
        .get("user-agent")
        .map(String::as_str)
        .unwrap_or("Unknown browser")
        .chars()
        .take(512)
        .collect();
    let Ok(address) = stream.peer_addr() else {
        return unavailable();
    };
    if request.path == "/session" {
        let Some(key) = idempotency_key(request) else {
            return Response::text("400 Bad Request", "A valid Idempotency-Key is required.\n");
        };
        return login(body, key, &agent, &address.ip().to_string(), origin);
    }
    revoke(request, body, &agent, &address.ip().to_string(), origin)
}

fn dns_guidance(body: &[u8]) -> Response {
    let Ok(request) = serde_json::from_slice(body) else {
        return bad_request();
    };
    match crate::setup::dns_records(request) {
        Some(records) => Response::json(records),
        None => Response::text(
            "400 Bad Request",
            "Enter a domain name such as example.org.\n",
        ),
    }
}

fn register(body: &[u8]) -> Response {
    use crate::setup::RegistrationFailure;
    let Ok(registration) = serde_json::from_slice(body) else {
        return bad_request();
    };
    match crate::setup::register(registration) {
        Ok(account) => Response::json(account),
        Err(RegistrationFailure::InvalidCredentials) => Response::text(
            "400 Bad Request",
            "Enter a valid email and a password of 12 to 1,024 bytes.\n",
        ),
        Err(RegistrationFailure::InvalidLink) => Response::text(
            "403 Forbidden",
            "This setup link is invalid, expired, or already used. If setup is incomplete, ask the server operator for a fresh link.\n",
        ),
        Err(RegistrationFailure::Unavailable) => unavailable(),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LoginRequest {
    username: String,
    password: String,
}

fn login(body: &[u8], key: &str, agent: &str, ip: &str, origin: &Origin) -> Response {
    let Ok(LoginRequest { username, password }) = serde_json::from_slice(body) else {
        return bad_request();
    };
    if username.is_empty()
        || username.len() > 254
        || !username.is_ascii()
        || username.chars().any(char::is_control)
        || password.is_empty()
        || password.len() > 1024
    {
        return bad_request();
    }
    match browser_auth::login(&username, &password, key, agent, ip) {
        Ok(token) => {
            Response::json(SessionOutcome::SignedIn(true)).cookie(cookie(&token, false, origin))
        }
        Err(LoginFailure::Invalid) => unauthorized(),
        Err(LoginFailure::Throttled) => {
            Response::text("429 Too Many Requests", "try again later\n")
        }
        Err(LoginFailure::Unavailable) => unavailable(),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LogoutRequest {}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeRequest {
    id: String,
}

fn revocation_target(body: &[u8], logout: bool) -> Option<Option<i64>> {
    if logout {
        serde_json::from_slice::<Object<LogoutRequest>>(body).ok()?;
        Some(None)
    } else {
        let Object(request): Object<RevokeRequest> = serde_json::from_slice(body).ok()?;
        let id = request.id.parse::<i64>().ok().filter(|id| *id > 0)?;
        Some(Some(id))
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
enum SessionOutcome {
    SignedIn(bool),
    SignedOut(bool),
    Revoked(bool),
}

fn revoke(request: &Request, body: &[u8], agent: &str, ip: &str, origin: &Origin) -> Response {
    let Some(token) = &request.session else {
        return if validate_json(body).is_ok() {
            unauthorized()
        } else {
            bad_request()
        };
    };
    let logout = request.path == "/session/logout";
    let Some(target) = revocation_target(body, logout) else {
        return bad_request();
    };
    match browser_auth::revoke(token, target, logout, agent, ip) {
        Ok(_) if logout => {
            Response::json(SessionOutcome::SignedOut(true)).cookie(cookie("", true, origin))
        }
        Ok(true) => Response::json(SessionOutcome::Revoked(true)),
        Ok(false) => Response::text("404 Not Found", "not found\n"),
        Err(_) => unavailable(),
    }
}

pub(crate) fn security_state(request: &Request) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    let Some(token) = &request.session else {
        return unauthorized();
    };
    match browser_auth::security_state(token, request.path == "/auth/events") {
        Ok(body) => crate::http::account_response(&identity, body),
        Err(_) => unavailable(),
    }
}
