use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

struct Listener {
    child: Child,
    port: u16,
}

impl Listener {
    fn start(mut command: Command, bind_var: &str) -> Self {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut child = command
            .env(bind_var, format!("127.0.0.1:{port}"))
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(child.try_wait().unwrap().is_none(), "listener exited");
            assert!(Instant::now() < deadline, "listener did not start");
            std::thread::sleep(Duration::from_millis(25));
        }
        Self { child, port }
    }

    fn connect(&self) -> TcpStream {
        let socket = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(7)))
            .unwrap();
        socket
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Files(PathBuf);

impl Files {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(justobox_server::browser_auth::random_token().unwrap());
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_justobox-server"))
}

fn request(mut stream: impl Read + Write, method: &str, host: &str, path: &str) -> String {
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn https_fixture() -> (Files, Listener, Arc<rustls::ClientConfig>) {
    let files = Files::new();
    fs::write(files.0.join("index.html"), "<h1>Justobox</h1>").unwrap();
    fs::write(
        files.0.join("manifest.json"),
        r#"{"assets":[{"url":"/","file":"index.html","contentType":"text/html; charset=utf-8"}]}"#,
    )
    .unwrap();
    let profile = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/submission_support");
    let certificate = profile.join("cert.pem");
    let mut cmd = command();
    cmd.env("JUSTOBOX_HTTPS", "1")
        .env_remove("JUSTOBOX_TLS_GENERATIONS")
        .env("JUSTOBOX_TLS_CERT_FILE", &certificate)
        .env("JUSTOBOX_TLS_KEY_FILE", profile.join("key.pem"))
        .env("JUSTOBOX_DB_PASSWORD_FILE", profile.join("db-password.txt"))
        .env("JUSTOBOX_DB_HOST", "127.0.0.1")
        .env("JUSTOBOX_DB_PORT", "1")
        .env("JUSTOBOX_WEB_DIR", &files.0)
        .env("JUSTOBOX_BROWSER_ORIGIN", "https://localhost");
    let listener = Listener::start(cmd, "JUSTOBOX_BIND");
    let mut anchors = rustls::RootCertStore::empty();
    anchors
        .add(
            rustls_pemfile::certs(&mut fs::read(certificate).unwrap().as_slice())
                .next()
                .unwrap()
                .unwrap(),
        )
        .unwrap();
    let config = Arc::new(
        rustls::ClientConfig::builder()
            .with_root_certificates(anchors)
            .with_no_client_auth(),
    );
    (files, listener, config)
}

#[test]
fn attachment_upload_requires_a_browser_session_and_same_origin() {
    let (_files, listener, config) = https_fixture();
    let upload = |headers: &str| {
        let tls =
            rustls::ClientConnection::new(Arc::clone(&config), "localhost".try_into().unwrap())
                .unwrap();
        let mut connection = rustls::StreamOwned::new(tls, listener.connect());
        write!(
            connection,
            "POST /compose/attachments HTTP/1.1\r\nHost: localhost\r\n{headers}Content-Length: 1\r\n\r\nx"
        )
        .unwrap();
        let mut response = String::new();
        connection.read_to_string(&mut response).unwrap();
        response
    };

    let anonymous = upload("Origin: https://localhost\r\n");
    let cookie = "a".repeat(64);
    let foreign = upload(&format!(
        "Origin: https://foreign.test\r\nCookie: justobox_session={cookie}\r\n"
    ));

    assert!(anonymous.starts_with("HTTP/1.1 401"), "{anonymous}");
    assert!(foreign.starts_with("HTTP/1.1 403"), "{foreign}");
}

#[test]
fn rust_https_serves_web_assets_with_the_browser_security_headers() {
    let (_files, listener, config) = https_fixture();
    let fetch = |method| {
        let tls =
            rustls::ClientConnection::new(Arc::clone(&config), "localhost".try_into().unwrap())
                .unwrap();
        request(
            rustls::StreamOwned::new(tls, listener.connect()),
            method,
            "localhost",
            "/?v=1",
        )
    };
    let response = fetch("GET");
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains("frame-ancestors 'none'"));
    assert!(response.ends_with("<h1>Justobox</h1>"));
    let head = fetch("HEAD");
    assert_eq!(
        head,
        response.split_once("\r\n\r\n").unwrap().0.to_owned() + "\r\n\r\n"
    );
}

#[test]
fn acme_serves_only_the_requested_hosts_challenge_and_redirects_web_requests() {
    let files = Files::new();
    for (name, content) in [("web", "web-proof"), ("mail", "mail-proof")] {
        let directory = files.0.join(name).join(".well-known/acme-challenge");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(name), content).unwrap();
    }
    let mut cmd = command();
    cmd.arg("acme-http")
        .env("JUSTOBOX_BROWSER_ORIGIN", "https://web.example.test")
        .env("JUSTOBOX_ACME_MAIL_HOST", "mail.example.test")
        .env("JUSTOBOX_ACME_WEBROOT", &files.0);
    let listener = Listener::start(cmd, "JUSTOBOX_ACME_BIND");
    let request = |host, path| request(listener.connect(), "GET", host, path);
    let web = "/.well-known/acme-challenge/web";
    let mail = "/.well-known/acme-challenge/mail";
    assert!(request("web.example.test", web).ends_with("web-proof"));
    assert!(request("mail.example.test", mail).ends_with("mail-proof"));
    assert!(request("web.example.test", mail).starts_with("HTTP/1.1 404"));
    assert!(request("mail.example.test", web).starts_with("HTTP/1.1 404"));
    assert!(request("foreign.example.test", web).starts_with("HTTP/1.1 404"));
    assert!(
        request("web.example.test", "/.well-known/acme-challenge/../token")
            .starts_with("HTTP/1.1 404")
    );
    assert!(request("web.example.test", "/setup")
        .contains("Location: https://web.example.test/setup\r\n"));
}

#[test]
fn shared_acme_hostname_serves_web_and_mail_challenges() {
    let files = Files::new();
    let host = "dev.example.test";
    for (name, token) in [("web", "web-proof"), ("mail", "mail-proof")] {
        let directory = files.0.join(name).join(".well-known/acme-challenge");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(token), token).unwrap();
    }
    let mut cmd = command();
    cmd.arg("acme-http")
        .env("JUSTOBOX_BROWSER_ORIGIN", format!("https://{host}"))
        .env("JUSTOBOX_ACME_MAIL_HOST", host)
        .env("JUSTOBOX_ACME_WEBROOT", &files.0);
    let listener = Listener::start(cmd, "JUSTOBOX_ACME_BIND");

    for token in ["web-proof", "mail-proof"] {
        let path = format!("/.well-known/acme-challenge/{token}");
        let response = request(listener.connect(), "GET", host, &path);
        assert!(response.starts_with("HTTP/1.1 200"), "{response}");
        assert!(response.ends_with(token));
    }
}
