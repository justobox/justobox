use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// Keep another test from reserving the same port between releasing our listener
// and the child binding it. Tests run concurrently once startup is complete.
static STARTUP: Mutex<()> = Mutex::new(());

pub struct Service {
    child: Child,
    address: SocketAddr,
    secret: std::path::PathBuf,
}

impl Service {
    pub fn given_database_is_unavailable() -> Self {
        Self::given_origin("http://127.0.0.1:8080")
    }

    pub fn given_origin(origin: &str) -> Self {
        let _startup = STARTUP.lock().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let secret = std::env::temp_dir().join(format!(
            "justobox-http-test-{}-{}",
            std::process::id(),
            address.port()
        ));
        std::fs::write(&secret, "test-password-never-log").unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
            .env("JUSTOBOX_BROWSER_ORIGIN", origin)
            .env("JUSTOBOX_BIND", address.to_string())
            .env("JUSTOBOX_DB_HOST", "127.0.0.1")
            .env("JUSTOBOX_DB_PORT", "1")
            .env("JUSTOBOX_DB_PASSWORD_FILE", &secret)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let service = Self {
            child,
            address,
            secret,
        };
        service.wait_until_listening();
        service
    }

    fn wait_until_listening(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(self.address).is_err() {
            assert!(Instant::now() < deadline, "service did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn connection(&self) -> TcpStream {
        let stream = TcpStream::connect(self.address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
    }

    pub fn request(&self, method: &str, path: &str) -> String {
        self.raw_request(format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes())
    }

    pub fn raw_request(&self, bytes: &[u8]) -> String {
        let mut stream = self.connection();
        stream.write_all(bytes).unwrap();
        Self::response(&mut stream)
    }

    pub fn fragmented_liveness_request(&self) -> String {
        let mut stream = self.connection();
        stream.write_all(b"GET /li").unwrap();
        std::thread::sleep(Duration::from_millis(40));
        stream.write_all(b"ve HTTP/1.1\r\n\r\n").unwrap();
        Self::response(&mut stream)
    }

    pub fn oversized_header_request(&self) -> String {
        self.raw_request(
            format!(
                "GET /live HTTP/1.1\r\nX-Large: {}\r\n\r\n",
                "x".repeat(9000)
            )
            .as_bytes(),
        )
    }

    pub fn response(stream: &mut TcpStream) -> String {
        let mut response = String::new();
        if let Err(error) = stream.read_to_string(&mut response) {
            // Rejected requests can leave unread bytes, causing a TCP reset on close.
            assert_eq!(error.kind(), std::io::ErrorKind::ConnectionReset);
        }
        response
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.secret);
    }
}
