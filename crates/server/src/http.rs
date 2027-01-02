use crate::web_connection::Connection;
use justobox_server::{auth, mailbox::Error};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

pub(crate) struct Request {
    pub(crate) version: String,
    pub(crate) method: String,
    pub(crate) path: String,
    authorization: Option<String>,
    pub(crate) length: usize,
    pub(crate) content_type: Option<String>,
    pub(crate) fields: std::collections::BTreeMap<String, String>,
    pub(crate) session: Option<String>,
}

pub(crate) struct Response {
    status: &'static str,
    body: Vec<u8>,
    content_type: String,
    attachment: bool,
    cookie: Option<String>,
    application: bool,
    location: Option<String>,
    suppress_body: bool,
}

impl Response {
    pub(crate) fn json(body: impl serde::Serialize) -> Self {
        Self::json_status("200 OK", body)
    }

    pub(crate) fn json_status(status: &'static str, body: impl serde::Serialize) -> Self {
        let Ok(body) = serde_json::to_vec(&body) else {
            return Self::text("500 Internal Server Error", "serialization failed\n");
        };
        Self {
            status,
            body,
            content_type: "application/json".into(),
            attachment: false,
            cookie: None,
            application: false,
            location: None,
            suppress_body: false,
        }
    }
    pub(crate) fn text(status: &'static str, body: &str) -> Self {
        Self {
            status,
            body: body.as_bytes().into(),
            content_type: "text/plain".into(),
            attachment: false,
            cookie: None,
            application: false,
            location: None,
            suppress_body: false,
        }
    }

    pub(crate) fn download(body: Vec<u8>) -> Self {
        Self {
            status: "200 OK",
            body,
            content_type: "application/octet-stream".into(),
            attachment: true,
            cookie: None,
            application: false,
            location: None,
            suppress_body: false,
        }
    }

    pub(crate) fn asset(body: &str, content_type: &str) -> Self {
        Self {
            status: "200 OK",
            body: body.as_bytes().into(),
            content_type: content_type.into(),
            attachment: false,
            cookie: None,
            application: true,
            location: None,
            suppress_body: false,
        }
    }

    pub(crate) fn redirect(location: String) -> Self {
        let mut response = Self::text("301 Moved Permanently", "");
        response.location = Some(location);
        response
    }

    pub(crate) fn cookie(mut self, cookie: String) -> Self {
        self.cookie = Some(cookie);
        self
    }

    pub(crate) fn write(self, stream: &mut Connection) {
        let timeout = if self.attachment {
            Duration::from_secs(120)
        } else {
            Duration::from_secs(2)
        };
        stream.set_write_deadline(Instant::now() + timeout);
        let challenge = if self.status == "401 Unauthorized" {
            "WWW-Authenticate: Bearer\r\n"
        } else {
            ""
        };
        let disposition = if self.attachment {
            "Content-Disposition: attachment; filename=\"attachment.bin\"\r\n"
        } else {
            ""
        };
        let policy = if self.application {
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
        } else {
            "default-src 'none'; sandbox"
        };
        let cookie = self
            .cookie
            .map(|value| format!("Set-Cookie: {value}\r\n"))
            .unwrap_or_default();
        let location = self
            .location
            .map(|value| format!("Location: {value}\r\n"))
            .unwrap_or_default();
        let response = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: {policy}\r\n{challenge}{disposition}{cookie}{location}\r\n",
            self.status, self.content_type, self.body.len()
        );
        if stream.write_all(response.as_bytes()).is_ok() && !self.suppress_body {
            let _ = stream.write_all(&self.body);
        }
    }
}

pub(crate) fn read_headers(stream: &mut Connection) -> Result<String, Error> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut headers = Vec::new();
    let mut first_line_end = None;
    while headers.len() < 8192 {
        stream.set_read_deadline(deadline);
        let mut byte = [0];
        if stream.read(&mut byte)? == 0 {
            return Err("incomplete request".into());
        }
        headers.push(byte[0]);
        if first_line_end.is_none() {
            if headers.len() > 1024 {
                return Err("request line too large".into());
            }
            if headers.ends_with(b"\r\n") {
                first_line_end = Some(headers.len() - 2);
            }
        }
        if headers.ends_with(b"\r\n\r\n") {
            return Ok(String::from_utf8(headers)?);
        }
    }
    Err("request too large".into())
}

fn header(line: &str) -> Result<(&str, &str), Error> {
    let (name, value) = line.split_once(':').ok_or("invalid header")?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
        || !value
            .bytes()
            .all(|byte| byte == b'\t' || (32..=126).contains(&byte))
    {
        return Err("invalid header".into());
    }
    Ok((name, value.trim_matches([' ', '\t'])))
}

pub(crate) fn parse(headers: &str) -> Result<Request, Error> {
    let mut lines = headers.split("\r\n");
    let parts: Vec<_> = lines.next().ok_or("missing request")?.split(' ').collect();
    if parts.len() != 3
        || parts[0].is_empty()
        || !parts[1].starts_with('/')
        || !matches!(parts[2], "HTTP/1.0" | "HTTP/1.1")
    {
        return Err("invalid request".into());
    }
    let mut request = Request {
        version: parts[2].into(),
        method: parts[0].into(),
        path: parts[1].into(),
        authorization: None,
        length: 0,
        content_type: None,
        fields: Default::default(),
        session: None,
    };
    parse_fields(&mut request, lines)?;
    if request.length > 0
        && !(request.method == "POST"
            && (matches!(
                request.path.as_str(),
                "/jmap" | "/compose" | "/compose/attachments"
            ) || crate::browser::accepts_post(&request.path)))
    {
        return Err("unexpected body".into());
    }
    request.session =
        crate::browser::session_cookie(request.fields.get("cookie").map(String::as_str))?;
    if request.session.is_some() && request.authorization.is_some() {
        return Err("ambiguous credentials".into());
    }
    Ok(request)
}

fn parse_fields<'a>(
    request: &mut Request,
    lines: impl Iterator<Item = &'a str>,
) -> Result<(), Error> {
    let mut length_seen = false;
    for line in lines.take_while(|line| !line.is_empty()) {
        let (name, value) = header(line)?;
        if request
            .fields
            .insert(name.to_ascii_lowercase(), value.into())
            .is_some()
        {
            return Err("duplicate header".into());
        }
        if name.eq_ignore_ascii_case("authorization") {
            if request.authorization.is_some() {
                return Err("duplicate authorization".into());
            }
            request.authorization = Some(value.into());
        }
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err("transfer encoding unsupported".into());
        }
        if name.eq_ignore_ascii_case("content-length") {
            if length_seen || value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err("ambiguous length".into());
            }
            request.length = value.parse()?;
            length_seen = true;
        }
        if name.eq_ignore_ascii_case("content-type") {
            if request.content_type.is_some() {
                return Err("duplicate content type".into());
            }
            request.content_type = Some(value.into());
        }
    }
    Ok(())
}

impl Request {
    pub(crate) fn identity(&self) -> Result<auth::Identity, Response> {
        let result = if let Some(token) = &self.session {
            justobox_server::browser_auth::authenticate(token)
        } else if let Some(token) = auth::bearer(self.authorization.as_deref()) {
            auth::authenticate(token)
        } else {
            return Err(Response::text("401 Unauthorized", "unauthorized\n"));
        };
        match result {
            Ok(Some(identity)) => Ok(identity),
            Ok(None) => Err(Response::text("401 Unauthorized", "unauthorized\n")),
            Err(_) => Err(Response::text("503 Service Unavailable", "unavailable\n")),
        }
    }
}

fn account(request: &Request) -> Response {
    match request.identity() {
        Ok(identity) => match auth::account_details(&identity) {
            Ok(Some(details)) => account_response(&identity, details),
            Ok(None) => Response::text("401 Unauthorized", "unauthorized\n"),
            Err(_) => Response::text("503 Service Unavailable", "unavailable\n"),
        },
        Err(response) => response,
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountResponse<T> {
    tenant_id: String,
    account_id: String,
    #[serde(flatten)]
    data: T,
}

pub(crate) fn account_response(identity: &auth::Identity, data: impl serde::Serialize) -> Response {
    Response::json(AccountResponse {
        tenant_id: identity.tenant.to_string(),
        account_id: identity.account.to_string(),
        data,
    })
}

fn sent(request: &Request, before: Option<i64>) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    match justobox_server::mail_submission::sent::list(identity.tenant, identity.account, before) {
        Ok(sends) => account_response(&identity, sends),
        Err(_) => Response::text(
            "503 Service Unavailable",
            "Unable to load Sent. Please retry.\n",
        ),
    }
}

fn sent_message(request: &Request, id: &str) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    if let Some((id, part)) = id.split_once("/attachments/") {
        let (Ok(id), Ok(part)) = (id.parse::<i64>(), part.parse::<u32>()) else {
            return Response::text("404 Not Found", "Sent attachment unavailable.\n");
        };
        return match justobox_server::mail_submission::sent::attachment(
            identity.tenant,
            identity.account,
            id,
            part,
        ) {
            Ok(Some(bytes)) => Response::download(bytes),
            Ok(None) => Response::text("404 Not Found", "Sent attachment unavailable.\n"),
            Err(_) => Response::text(
                "503 Service Unavailable",
                "Unable to load attachment. Please retry.\n",
            ),
        };
    }
    let Ok(id) = id.parse::<i64>() else {
        return Response::text("404 Not Found", "Sent message unavailable.\n");
    };
    match justobox_server::mail_submission::sent::read(identity.tenant, identity.account, id) {
        Ok(Some(message)) => account_response(&identity, message),
        Ok(None) => Response::text("404 Not Found", "Sent message unavailable.\n"),
        Err(_) => Response::text(
            "503 Service Unavailable",
            "Unable to load message. Please retry.\n",
        ),
    }
}

fn asset(request: &Request, assets: &justobox_server::web_assets::Assets) -> Option<Response> {
    if !matches!(request.method.as_str(), "GET" | "HEAD") {
        return None;
    }
    let path = request
        .path
        .split_once('?')
        .map_or(request.path.as_str(), |(path, _)| path);
    let path = if path == "/sign-in" || crate::mail_folders::is_mail_page(path) {
        "/"
    } else {
        path
    };
    let asset = assets.find(path)?;
    let mut response = Response::asset(&asset.body, &asset.content_type);
    response.suppress_body = request.method == "HEAD";
    Some(response)
}

fn route(request: &Request, assets: &justobox_server::web_assets::Assets) -> Response {
    if let Some(response) = asset(request, assets) {
        return response;
    }
    if request.method != "GET" {
        return Response::text("405 Method Not Allowed", "method not allowed\n");
    }
    match request.path.as_str() {
        "/live" => Response::text("200 OK", "alive\n"),
        "/ready" if crate::ready() => Response::text(
            "200 OK",
            &format!("schema_version={}\n", crate::SCHEMA_VERSION),
        ),
        "/ready" => Response::text("503 Service Unavailable", "unavailable\n"),
        "/account" => account(request),
        "/admin/accounts" => crate::account_invites::list(request),
        "/compose/readiness" => crate::compose::readiness(request),
        "/sent" => sent(request, None),
        "/sessions" | "/auth/events" => crate::browser::security_state(request),
        crate::app_passwords::PATH => crate::app_passwords::get(request),
        _ => mail_resource(request),
    }
}

fn mail_resource(request: &Request) -> Response {
    match request.path.as_str() {
        path if path.starts_with("/mail-data/") => crate::mail_folders::get(request),
        path if path
            .strip_prefix(crate::mail_folders::MESSAGES)
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(['?', '/'])) =>
        {
            crate::mail_folders::get_messages(request)
        }
        path if path.starts_with("/sent/message/") => {
            sent_message(request, &path["/sent/message/".len()..])
        }
        path if path.starts_with("/sent/before/") => {
            match path["/sent/before/".len()..].parse::<i64>() {
                Ok(before) if before > 0 => sent(request, Some(before)),
                _ => Response::text("400 Bad Request", "Invalid Sent page.\n"),
            }
        }
        path if path.starts_with("/messages/") => match request.identity() {
            Ok(identity) => crate::content::read(path, &identity),
            Err(response) => response,
        },
        _ => Response::text("404 Not Found", "not found\n"),
    }
}

fn jmap(stream: &mut Connection, request: &Request) -> Response {
    let identity = match request.identity() {
        Ok(identity) => identity,
        Err(response) => return response,
    };
    if request.length > 16384 {
        return Response::text("413 Content Too Large", "request too large\n");
    }
    if request.content_type.as_deref() != Some("application/json") {
        return Response::text("415 Unsupported Media Type", "expected application/json\n");
    }
    match read_body(stream, request.length).and_then(|body| crate::jmap::execute(identity, &body)) {
        Ok(body) => Response::json(body),
        Err(crate::jmap::Failure::Invalid) => Response::text("400 Bad Request", "bad request\n"),
        Err(crate::jmap::Failure::Unavailable) => {
            Response::text("503 Service Unavailable", "unavailable\n")
        }
    }
}

pub(crate) fn read_body(
    stream: &mut Connection,
    length: usize,
) -> Result<Vec<u8>, crate::jmap::Failure> {
    read_body_with_timeout(stream, length, Duration::from_secs(2))
}

pub(crate) fn read_body_with_timeout(
    stream: &mut Connection,
    length: usize,
    timeout: Duration,
) -> Result<Vec<u8>, crate::jmap::Failure> {
    let deadline = Instant::now() + timeout;
    let mut body = vec![0; length];
    let mut received = 0;
    while received < length {
        stream.set_read_deadline(deadline);
        let count = stream
            .read(&mut body[received..])
            .map_err(|_| crate::jmap::Failure::Invalid)?;
        if count == 0 {
            return Err(crate::jmap::Failure::Invalid);
        }
        received += count;
    }
    Ok(body)
}

pub fn handle(
    mut stream: Connection,
    origin: &justobox_server::configuration::Origin,
    assets: &justobox_server::web_assets::Assets,
) {
    let response = match read_headers(&mut stream).and_then(|headers| parse(&headers)) {
        Ok(request) if request.method == "POST" && request.path == "/compose" => {
            crate::compose::send(&mut stream, &request, origin)
        }
        Ok(request) if request.method == "POST" && request.path == "/compose/attachments" => {
            crate::attachment_upload::handle(&mut stream, &request, origin)
        }
        Ok(request) if request.method == "POST" && request.path.starts_with("/compose/undo/") => {
            crate::compose::undo(&request, origin)
        }
        Ok(request) if request.method == "POST" && request.path == "/jmap" => {
            if request.session.is_some() && !crate::browser::same_origin(&request, origin) {
                crate::browser::forbidden(origin)
            } else {
                jmap(&mut stream, &request)
            }
        }
        Ok(request) if request.path == "/events" => {
            crate::events::upgrade(stream, &request, origin);
            return;
        }
        Ok(request) if request.method == "POST" && crate::browser::accepts_post(&request.path) => {
            crate::browser::post(&mut stream, &request, origin)
        }
        Ok(request) => route(&request, assets),
        Err(_) => Response::text("400 Bad Request", "bad request\n"),
    };
    response.write(&mut stream);
}
