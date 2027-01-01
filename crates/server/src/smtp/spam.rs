use bytes::Bytes;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Duration;

const SCAN_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum Scan {
    Unchecked,
    Checked {
        score: f64,
        action: String,
        rules: Vec<String>,
    },
}

#[derive(Deserialize)]
struct Report {
    score: f64,
    action: String,
    symbols: BTreeMap<String, serde::de::IgnoredAny>,
}

pub(super) struct Envelope<'a> {
    pub ip: Option<IpAddr>,
    pub helo: &'a str,
    pub sender: &'a str,
    pub recipients: &'a [String],
}

#[derive(Clone)]
pub(super) struct Scanner(Url);

impl Scanner {
    pub fn new(origin: &str) -> Option<Self> {
        let mut url = Url::parse(origin).ok()?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return None;
        }
        url.set_path("/checkv2");
        Some(Self(url))
    }

    pub fn scan(&self, message: Bytes, envelope: Envelope<'_>) -> Scan {
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()
            .and_then(|runtime| runtime.block_on(self.request(message, envelope)).ok());
        match result {
            Some(report) => Scan::Checked {
                score: report.score,
                action: report.action,
                rules: report.symbols.into_keys().collect(),
            },
            None => {
                eprintln!("Inbound spam scan unavailable");
                Scan::Unchecked
            }
        }
    }

    async fn request(
        &self,
        message: Bytes,
        envelope: Envelope<'_>,
    ) -> Result<Report, crate::mailbox::Error> {
        let client = Client::builder()
            .timeout(SCAN_TIMEOUT)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut request = client
            .post(self.0.clone())
            .header("Content-Type", "message/rfc822")
            .header("From", envelope.sender)
            .body(message);
        if let Ok(helo) = reqwest::header::HeaderValue::from_str(envelope.helo) {
            request = request.header("Helo", helo);
        }
        if let Some(ip) = envelope.ip {
            request = request.header("IP", ip.to_string());
        }
        for recipient in envelope.recipients {
            request = request.header("Rcpt", recipient);
        }
        let mut response = request.send().await?;
        if !response.status().is_success() {
            return Err("scanner request failed".into());
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
                return Err("scanner response too large".into());
            }
            body.extend_from_slice(&chunk);
        }
        decode_report(&body)
    }
}
fn decode_report(body: &[u8]) -> Result<Report, crate::mailbox::Error> {
    let report: Report = serde_json::from_slice(body)?;
    if report.action.contains('\0') || report.symbols.keys().any(|rule| rule.contains('\0')) {
        return Err("invalid scanner response text".into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    const VALID_REPORT: &str = r#"{"score":12.5,"action":"reject","symbols":{"TEST":{}}}"#;

    #[test]
    fn scanner_receives_original_bytes_and_smtp_envelope() {
        assert!(matches!(
            scan_with("example.test", VALID_REPORT),
            Scan::Checked { score: 12.5, .. }
        ));
    }

    #[test]
    fn invalid_greeting_metadata_does_not_skip_scanning() {
        assert!(matches!(
            scan_with("bad\x01", VALID_REPORT),
            Scan::Checked { .. }
        ));
    }

    #[test]
    fn postgres_incompatible_and_oversized_results_are_unchecked() {
        let invalid = r#"{"score":12.5,"action":"reject\u0000","symbols":{"TEST":{}}}"#;
        assert!(matches!(
            scan_with("example.test", invalid),
            Scan::Unchecked
        ));
        let oversized = format!("{VALID_REPORT}{}", " ".repeat(MAX_RESPONSE_BYTES));
        assert!(matches!(
            scan_with("example.test", &oversized),
            Scan::Unchecked
        ));
    }

    fn scan_with(helo: &str, body: &str) -> Scan {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let body = body.to_owned();
        let expect_helo = helo == "example.test";
        let server = std::thread::spawn(move || inspect_scan(listener, &body, expect_helo));
        let result = Scanner::new(&format!("http://{address}")).unwrap().scan(
            b"message"[..].to_vec().into(),
            Envelope {
                ip: "192.0.2.1".parse().ok(),
                helo,
                sender: "sender@example.test",
                recipients: &["owner@example.test".into()],
            },
        );
        server.join().unwrap();
        result
    }

    fn inspect_scan(listener: TcpListener, response: &str, expect_helo: bool) {
        let mut socket = accept_scan(listener);
        let mut reader = BufReader::new(&mut socket);
        let mut headers = String::new();
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            headers.push_str(&line);
        }
        assert!(headers.starts_with("POST /checkv2 HTTP/1.1\r\n"));
        let headers = headers.to_ascii_lowercase();
        assert!(headers.contains("ip: 192.0.2.1\r\n"));
        assert_eq!(headers.contains("helo: example.test\r\n"), expect_helo);
        assert!(headers.contains("from: sender@example.test\r\n"));
        assert!(headers.contains("rcpt: owner@example.test\r\n"));
        let mut body = [0; 7];
        reader.read_exact(&mut body).unwrap();
        assert_eq!(&body, b"message");
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{response}",
            response.len()
        )
        .unwrap();
    }

    fn accept_scan(listener: TcpListener) -> std::net::TcpStream {
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "scanner received no request"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("test scanner listener failed: {error}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket
    }
}
