use crate::http::{read_body, Request, Response};
use justobox_server::{
    browser_auth::{self, LoginFailure},
    configuration::Origin,
    mailbox::Error,
};
use serde_json::{json, Value};
use std::net::TcpStream;

pub(crate) fn asset(path: &str) -> Option<Response> {
    let (body, kind) = match path {
        "/" => (
            include_str!("../web/index.html"),
            "text/html; charset=utf-8",
        ),
        "/setup" => (
            include_str!("../web/setup.html"),
            "text/html; charset=utf-8",
        ),
        "/assets/setup.js" => (
            include_str!("../web/setup.js"),
            "text/javascript; charset=utf-8",
        ),
        "/assets/inbox.js" => (
            include_str!("../web/inbox.js"),
            "text/javascript; charset=utf-8",
        ),
        "/assets/inbox.css" => (include_str!("../web/inbox.css"), "text/css; charset=utf-8"),
        "/assets/alpine.js" => (
            include_str!("../web/vendor/alpine.js"),
            "text/javascript; charset=utf-8",
        ),
        _ => return None,
    };
    Some(Response::asset(body, kind))
}

pub(crate) fn same_origin(request: &Request, origin: &Origin) -> bool {
    request
        .fields
        .get("origin")
        .is_some_and(|value| origin.matches(value))
}

pub(crate) fn forbidden() -> Response {
    Response::text("403 Forbidden", "forbidden\n")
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
        "/session" | "/session/logout" | "/sessions/revoke" | "/setup" | "/setup/dns"
    )
}

pub(crate) fn post(stream: &mut TcpStream, request: &Request, origin: &Origin) -> Response {
    if !same_origin(request, origin) || (request.path == "/setup" && !origin.allows_setup()) {
        return forbidden();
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
        "/setup" => return register(&body),
        "/setup/dns" => return dns_guidance(&body),
        _ => {}
    }
    let Ok(body) = serde_json::from_slice::<Value>(&body) else {
        return bad_request();
    };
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
        return login(&body, &agent, &address.ip().to_string(), origin);
    }
    revoke(request, &body, &agent, &address.ip().to_string(), origin)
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
        Err(RegistrationFailure::InvalidLink) => forbidden(),
        Err(RegistrationFailure::Unavailable) => unavailable(),
    }
}

fn login(body: &Value, agent: &str, ip: &str, origin: &Origin) -> Response {
    let Some(object) = body.as_object().filter(|obj| obj.len() == 2) else {
        return bad_request();
    };
    let Some(username) = object.get("username").and_then(Value::as_str).filter(|s| {
        !s.is_empty() && s.len() <= 254 && s.is_ascii() && !s.chars().any(char::is_control)
    }) else {
        return bad_request();
    };
    let Some(password) = object
        .get("password")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 1024)
    else {
        return bad_request();
    };
    match browser_auth::login(username, password, agent, ip) {
        Ok(token) => Response::json(json!({"signedIn":true})).cookie(cookie(&token, false, origin)),
        Err(LoginFailure::Invalid) => unauthorized(),
        Err(LoginFailure::Throttled) => {
            Response::text("429 Too Many Requests", "try again later\n")
        }
        Err(LoginFailure::Unavailable) => unavailable(),
    }
}

fn revoke(request: &Request, body: &Value, agent: &str, ip: &str, origin: &Origin) -> Response {
    let Some(token) = &request.session else {
        return unauthorized();
    };
    let logout = request.path == "/session/logout";
    let Some(object) = body.as_object() else {
        return bad_request();
    };
    let target = if logout {
        if !object.is_empty() {
            return bad_request();
        }
        None
    } else {
        if object.len() != 1 {
            return bad_request();
        }
        let Some(id) = object
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| id.parse::<i64>().ok())
            .filter(|id| *id > 0)
        else {
            return bad_request();
        };
        Some(id)
    };
    match browser_auth::revoke(token, target, logout, agent, ip) {
        Ok(_) if logout => {
            Response::json(json!({"signedOut":true})).cookie(cookie("", true, origin))
        }
        Ok(true) => Response::json(json!({"revoked":true})),
        Ok(false) => Response::text("404 Not Found", "not found\n"),
        Err(_) => unavailable(),
    }
}

pub(crate) fn security_state(request: &Request) -> Response {
    if let Err(response) = request.identity() {
        return response;
    }
    let Some(token) = &request.session else {
        return unauthorized();
    };
    match browser_auth::security_state(token, request.path == "/auth/events") {
        Ok(body) => Response::json(body),
        Err(_) => unavailable(),
    }
}
