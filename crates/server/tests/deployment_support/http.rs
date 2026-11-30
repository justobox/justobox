use super::Stack;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::Duration;

pub struct HttpResponse {
    pub status: u16,
    pub headers: String,
    pub body: String,
}

impl HttpResponse {
    pub fn json(&self) -> Value {
        assert_eq!(self.status, 200, "expected a successful JSON response");
        assert!(self.headers.contains("Content-Type: application/json"));
        assert!(self.headers.contains("Cache-Control: no-store"));
        serde_json::from_str(&self.body).unwrap()
    }
}

pub fn wire(stack: &Stack, bytes: &[u8]) -> HttpResponse {
    wire_at(stack.port("app", "8080"), bytes)
}

pub fn wire_at(port: u16, bytes: &[u8]) -> HttpResponse {
    exchange(port, bytes, Duration::from_secs(10)).expect("complete application HTTP response")
}

fn exchange(port: u16, bytes: &[u8], timeout: Duration) -> std::io::Result<HttpResponse> {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(bytes)?;
    stream.shutdown(Shutdown::Write)?;
    let mut bytes = Vec::new();
    if let Err(error) = stream.read_to_end(&mut bytes) {
        if error.kind() != std::io::ErrorKind::ConnectionReset {
            return Err(error);
        }
    }
    parse_response(bytes)
}

fn parse_response(bytes: Vec<u8>) -> std::io::Result<HttpResponse> {
    let invalid = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let response = String::from_utf8(bytes).map_err(|_| invalid())?;
    let (headers, body) = response.split_once("\r\n\r\n").ok_or_else(invalid)?;
    let status = headers
        .split(' ')
        .nth(1)
        .ok_or_else(invalid)?
        .parse()
        .map_err(|_| invalid())?;
    Ok(HttpResponse {
        status,
        headers: headers.into(),
        body: body.into(),
    })
}

pub fn request(stack: &Stack, path: &str, token: Option<&str>, body: Option<&str>) -> HttpResponse {
    let authorization = token
        .map(|value| format!("Authorization: Bearer {value}\r\n"))
        .unwrap_or_default();
    let (method, content) = match body {
        Some(body) => (
            "POST",
            format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ),
        ),
        None => ("GET", "\r\n".into()),
    };
    wire(
        stack,
        format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n{authorization}{content}")
            .as_bytes(),
    )
}

pub fn readiness(stack: &Stack) -> u16 {
    readiness_at(stack.port("app", "8080"))
}

pub fn download(stack: &Stack, path: &str, token: Option<&str>) -> (u16, String, Vec<u8>) {
    let authorization = token
        .map(|token| format!("Authorization: Bearer {token}\r\n"))
        .unwrap_or_default();
    download_authorized(stack, path, &authorization)
}

pub fn download_cookie(stack: &Stack, path: &str, cookie: &str) -> (u16, String, Vec<u8>) {
    download_authorized(stack, path, &format!("Cookie: {cookie}\r\n"))
}

fn download_authorized(stack: &Stack, path: &str, authorization: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", stack.port("app", "8080"))).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\n{authorization}\r\n"
    )
    .unwrap();
    stream.shutdown(Shutdown::Write).unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    let split = bytes
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap();
    let headers = String::from_utf8(bytes[..split].to_vec()).unwrap();
    let status = headers.split(' ').nth(1).unwrap().parse().unwrap();
    (status, headers, bytes[split + 4..].to_vec())
}

fn readiness_at(port: u16) -> u16 {
    exchange(
        port,
        b"GET /ready HTTP/1.1\r\nHost: localhost\r\n\r\n",
        // Allow the service's two-second connection and statement budgets to finish.
        Duration::from_secs(5),
    )
    .map(|response| response.status)
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::readiness_at;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn when_json_request_fails_the_diagnostic_omits_the_response_body() {
        let response = super::HttpResponse {
            status: 403,
            headers: String::new(),
            body: "private response content".into(),
        };
        let panic = std::panic::catch_unwind(|| response.json()).unwrap_err();
        let message = panic.downcast_ref::<String>().unwrap();
        assert!(!message.contains(&response.body));
    }

    #[test]
    fn when_readiness_listener_is_unavailable_the_probe_reports_unavailable() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert_eq!(readiness_at(port), 0);
    }

    #[test]
    fn when_readiness_reply_is_incomplete_the_probe_reports_unavailable() {
        assert_eq!(probe_response(b"HTTP/1.1 200"), 0);
    }

    #[test]
    fn when_readiness_listener_recovers_the_probe_returns_its_current_status() {
        for status in [503, 200] {
            let reply = format!("HTTP/1.1 {status} status\r\nContent-Length: 0\r\n\r\n");
            assert_eq!(probe_response(reply.as_bytes()), status);
        }
    }

    #[test]
    fn when_readiness_verification_takes_longer_than_one_second_its_status_is_preserved() {
        let response = b"HTTP/1.1 503 unavailable\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(
            probe_after(response, std::time::Duration::from_millis(1200)),
            503
        );
    }

    fn probe_response(reply: &[u8]) -> u16 {
        probe_after(reply, std::time::Duration::ZERO)
    }

    fn probe_after(reply: &[u8], delay: std::time::Duration) -> u16 {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let (mut connection, _) = listener.accept().unwrap();
                connection
                    .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                    .unwrap();
                connection.read_to_end(&mut Vec::new()).unwrap();
                std::thread::sleep(delay);
                connection.write_all(reply).unwrap();
            });
            readiness_at(port)
        })
    }
}
