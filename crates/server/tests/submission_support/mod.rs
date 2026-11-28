use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
static STARTUP: Mutex<()> = Mutex::new(());
pub struct Submission {
    child: Child,
    port: u16,
}
pub struct Client {
    reader: BufReader<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>,
}
impl Submission {
    pub fn start() -> Self {
        Self::start_with(None)
    }
    pub fn start_with(managed: Option<&std::path::Path>) -> Self {
        let _guard = STARTUP.lock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/submission_support");
        let mut command = Command::new(env!("CARGO_BIN_EXE_justobox-server"));
        command.env_remove("JUSTOBOX_TLS_GENERATIONS");
        if let Some(directory) = managed {
            command.stderr(Stdio::from(
                std::fs::File::create(directory.join("listener.log")).unwrap(),
            ));
            command
                .env("JUSTOBOX_TLS_GENERATIONS", directory)
                .env("JUSTOBOX_TLS_TRUST_FILE", directory.join("roots.pem"))
                .env("JUSTOBOX_TLS_HOSTNAME", "localhost");
        }
        let child = command
            .arg("submission")
            .env("JUSTOBOX_SUBMISSION_BIND", format!("127.0.0.1:{port}"))
            .env("JUSTOBOX_TLS_CERT_FILE", root.join("cert.pem"))
            .env("JUSTOBOX_TLS_KEY_FILE", root.join("key.pem"))
            .env("JUSTOBOX_DB_PASSWORD_FILE", root.join("db-password.txt"))
            .env("JUSTOBOX_DB_HOST", "127.0.0.1")
            .env("JUSTOBOX_DB_PORT", "1")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut service = Self { child, port };
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                service.child.try_wait().unwrap().is_none(),
                "submission process exited"
            );
            assert!(Instant::now() < deadline, "submission did not listen");
            std::thread::sleep(Duration::from_millis(20));
        }
        service
    }
    pub fn connect(&self) -> Client {
        Client::at(self.port)
    }
    pub fn plaintext_reply(&self) -> Vec<u8> {
        use std::io::Read;
        let mut socket = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(7)))
            .unwrap();
        socket
            .write_all(b"EHLO client\r\nAUTH PLAIN credentials\r\n")
            .unwrap();
        let mut bytes = [0; 512];
        match socket.read(&mut bytes) {
            Ok(size) => bytes[..size].to_vec(),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) =>
            {
                Vec::new()
            }
            Err(error) => panic!("plaintext connection did not close: {error}"),
        }
    }
    pub fn trickled_handshake_closes(&self) -> bool {
        use std::io::Read;
        let mut socket = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        socket.write_all(&[22, 3, 3, 0, 255]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(7);
        while Instant::now() < deadline {
            if socket.write_all(&[0]).is_err() {
                return true;
            }
            match socket.read(&mut [0; 1]) {
                Ok(_) => return true,
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return true,
            }
        }
        false
    }
}
impl Drop for Submission {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Client {
    pub fn at(port: u16) -> Self {
        let cert = rustls_pemfile::certs(&mut &include_bytes!("cert.pem")[..])
            .next()
            .unwrap()
            .unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(cert).unwrap();
        let renewed = rustls_pemfile::certs(&mut &include_bytes!("renewed-cert.pem")[..])
            .next()
            .unwrap()
            .unwrap();
        roots.add(renewed).unwrap();
        let config = rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let connection =
            rustls::ClientConnection::new(Arc::new(config), "localhost".try_into().unwrap())
                .unwrap();
        let socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut client = Self {
            reader: BufReader::new(rustls::StreamOwned::new(connection, socket)),
        };
        assert!(client.reply().starts_with("220"));
        client
    }
    pub fn uses_renewed_certificate(&self) -> bool {
        let expected = rustls_pemfile::certs(&mut &include_bytes!("renewed-cert.pem")[..])
            .next()
            .unwrap()
            .unwrap();
        self.reader.get_ref().conn.peer_certificates().unwrap()[0] == expected
    }
    pub fn reply(&mut self) -> String {
        let mut response = String::new();
        loop {
            let mut line = String::new();
            self.reader.read_line(&mut line).unwrap();
            assert!(!line.is_empty(), "SMTP connection closed");
            let continued = line.as_bytes().get(3) == Some(&b'-');
            response.push_str(&line);
            if !continued {
                return response;
            }
        }
    }
    pub fn command(&mut self, command: &str) -> String {
        self.reader
            .get_mut()
            .write_all(format!("{command}\r\n").as_bytes())
            .unwrap();
        self.reply()
    }
}
