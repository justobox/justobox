use super::{wire, Accounts, HttpResponse};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// Per-run random acceptance password; no fixed credential lives in source.
pub fn password() -> &'static str {
    static PASSWORD: OnceLock<String> = OnceLock::new();
    PASSWORD.get_or_init(random_password)
}

pub fn random_password() -> String {
    justobox_server::browser_auth::random_token().unwrap()[..32].to_owned()
}

pub fn new_login_key() -> String {
    justobox_server::browser_auth::random_token().unwrap()[..32].to_owned()
}

pub struct Browser {
    pub accounts: Accounts,
}

impl Browser {
    pub fn given() -> Self {
        Self::provision(Accounts::given())
    }

    pub fn restored(stack: super::Stack) -> Self {
        Self::provision(Accounts { stack })
    }

    pub fn provision(accounts: Accounts) -> Self {
        let hash = justobox_server::browser_auth::hash_password(password().as_bytes()).unwrap();
        accounts.stack.sql(&format!("INSERT INTO justobox.auth_identities (tenant_id,account_id,method,subject) VALUES (1,1,'password','one@example.test'),(1,2,'password','two@example.test'),(2,1,'password','other@example.test'); INSERT INTO justobox.password_credentials SELECT id,'{hash}' FROM justobox.auth_identities"));
        Self { accounts }
    }

    pub fn login(&self, username: &str, password: &str) -> HttpResponse {
        self.login_with_key(username, password, &new_login_key())
    }

    pub fn login_with_key(&self, username: &str, password: &str, key: &str) -> HttpResponse {
        let body = json!({"username":username,"password":password}).to_string();
        let origin = self.accounts.stack.browser_origin();
        let request = format!(
            "POST /session HTTP/1.1\r\nOrigin: {origin}\r\nUser-Agent: Justobox acceptance browser\r\nIdempotency-Key: {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        wire(&self.accounts.stack, request.as_bytes())
    }

    pub fn deliver(&self) -> String {
        let mut smtp = super::SmtpConversation::connect(&self.accounts.stack);
        assert!(smtp.envelope(b"one@example.test").starts_with(b"250"));
        assert!(smtp
            .send(include_bytes!("../ui-message.eml"))
            .starts_with(b"250"));
        self.accounts.stack.sql("SELECT id FROM justobox.messages WHERE tenant_id=1 AND account_id=1 ORDER BY id DESC LIMIT 1").trim().to_string()
    }

    pub fn download(&self, path: &str, cookie: &str) -> (u16, String, Vec<u8>) {
        super::http::download_cookie(&self.accounts.stack, path, cookie)
    }

    pub fn cookie(&self, username: &str) -> String {
        let response = self.login(username, password());
        assert_eq!(response.status, 200, "{}", response.body);
        response
            .headers
            .lines()
            .find_map(|line| line.strip_prefix("Set-Cookie: "))
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string()
    }

    pub fn request(&self, path: &str, cookie: Option<&str>, body: Option<Value>) -> HttpResponse {
        self.request_from(
            path,
            cookie,
            body,
            Some(self.accounts.stack.browser_origin()),
        )
    }

    pub fn request_from(
        &self,
        path: &str,
        cookie: Option<&str>,
        body: Option<Value>,
        origin: Option<&str>,
    ) -> HttpResponse {
        let cookie = cookie
            .map(|value| format!("Cookie: {value}\r\n"))
            .unwrap_or_default();
        let (method, content) = match body {
            Some(body) => {
                let body = body.to_string();
                (
                    "POST",
                    format!(
                        "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    ),
                )
            }
            None => ("GET", "\r\n".into()),
        };
        let origin = origin
            .map(|value| format!("Origin: {value}\r\n"))
            .unwrap_or_default();
        let request = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n{origin}User-Agent: Justobox acceptance browser\r\n{cookie}{content}");
        wire(&self.accounts.stack, request.as_bytes())
    }

    pub fn jmap(&self, cookie: &str, calls: Value) -> Value {
        self.request("/jmap", Some(cookie), Some(json!({"using":["urn:ietf:params:jmap:core","urn:ietf:params:jmap:mail"],"methodCalls":calls}))).json()
    }

    pub fn socket(
        &self,
        cookie: &str,
    ) -> tungstenite::Result<tungstenite::WebSocket<std::net::TcpStream>> {
        self.socket_from(cookie, Some(self.accounts.stack.browser_origin()))
    }

    pub fn socket_from(
        &self,
        cookie: &str,
        origin: Option<&str>,
    ) -> tungstenite::Result<tungstenite::WebSocket<std::net::TcpStream>> {
        use tungstenite::client::IntoClientRequest;
        let port = self.accounts.stack.port("app", "8080");
        let mut request = format!("ws://127.0.0.1:{port}/events").into_client_request()?;
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("Origin", origin.parse().unwrap());
        }
        request
            .headers_mut()
            .insert("Cookie", cookie.parse().unwrap());
        let stream = std::net::TcpStream::connect(("127.0.0.1", port))?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
        stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;
        tungstenite::client(request, stream)
            .map(|(socket, _)| socket)
            .map_err(|error| match error {
                tungstenite::HandshakeError::Failure(error) => error,
                _ => panic!("blocking socket handshake interrupted"),
            })
    }

    pub fn with_earlier_uncommitted_mail(&self, action: impl FnOnce()) {
        std::thread::scope(|scope| {
            let transaction = scope.spawn(|| self.accounts.stack.sql("BEGIN; INSERT INTO justobox.messages (tenant_id,account_id,raw_message) VALUES(1,1,'earlier allocated message'); SELECT pg_sleep(6); COMMIT"));
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while self.accounts.stack.sql("SELECT count(*) FROM pg_stat_activity WHERE application_name='psql' AND wait_event='PgSleep'").trim()=="0" {
                assert!(std::time::Instant::now()<deadline,"earlier delivery did not reach pending commit");
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            action();
            transaction.join().unwrap();
        });
    }
}
