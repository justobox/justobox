use julim_server::{auth, mailbox::Error};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

struct Request {
    method: String,
    path: String,
    authorization: Option<String>,
}

struct Response {
    status: &'static str,
    body: String,
    content_type: &'static str,
}

impl Response {
    fn text(status: &'static str, body: &str) -> Self {
        Self {
            status,
            body: body.into(),
            content_type: "text/plain",
        }
    }

    fn write(self, stream: &mut TcpStream) {
        let challenge = if self.status == "401 Unauthorized" {
            "WWW-Authenticate: Bearer\r\n"
        } else {
            ""
        };
        let response = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n{challenge}\r\n{}",
            self.status, self.content_type, self.body.len(), self.body
        );
        let _ = stream.write_all(response.as_bytes());
    }
}

fn read_headers(stream: &mut TcpStream) -> Result<String, Error> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut headers = Vec::new();
    let mut first_line_end = None;
    while headers.len() < 8192 {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("request timeout")?;
        stream.set_read_timeout(Some(remaining))?;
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

fn parse(headers: &str) -> Result<Request, Error> {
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
        method: parts[0].into(),
        path: parts[1].into(),
        authorization: None,
    };
    for line in lines.take_while(|line| !line.is_empty()) {
        let (name, value) = header(line)?;
        if name.eq_ignore_ascii_case("authorization") {
            if request.authorization.is_some() {
                return Err("duplicate authorization".into());
            }
            request.authorization = Some(value.into());
        }
        if name.eq_ignore_ascii_case("transfer-encoding")
            || (name.eq_ignore_ascii_case("content-length") && value != "0")
        {
            return Err("request bodies are unsupported".into());
        }
    }
    Ok(request)
}

fn account(request: &Request) -> Response {
    let Some(token) = auth::bearer(request.authorization.as_deref()) else {
        return Response::text("401 Unauthorized", "unauthorized\n");
    };
    match auth::authenticate(token) {
        Ok(Some(identity)) => Response {
            status: "200 OK",
            body: format!(
                "{{\"tenantId\":\"{}\",\"accountId\":\"{}\"}}\n",
                identity.tenant, identity.account
            ),
            content_type: "application/json",
        },
        Ok(None) => Response::text("401 Unauthorized", "unauthorized\n"),
        Err(_) => Response::text("503 Service Unavailable", "unavailable\n"),
    }
}

fn route(request: &Request) -> Response {
    if request.method != "GET" {
        return Response::text("405 Method Not Allowed", "method not allowed\n");
    }
    match request.path.as_str() {
        "/live" => Response::text("200 OK", "alive\n"),
        "/ready" if crate::ready() => Response::text("200 OK", "schema_version=3\n"),
        "/ready" => Response::text("503 Service Unavailable", "unavailable\n"),
        "/account" => account(request),
        _ => Response::text("404 Not Found", "not found\n"),
    }
}

pub fn handle(mut stream: TcpStream) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let response = match read_headers(&mut stream).and_then(|headers| parse(&headers)) {
        Ok(request) => route(&request),
        Err(_) => Response::text("400 Bad Request", "bad request\n"),
    };
    response.write(&mut stream);
}
