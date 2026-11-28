use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
type Wire = BufReader<rustls::StreamOwned<rustls::ServerConnection, TcpStream>>;
type Deliveries = Arc<Mutex<Vec<Vec<u8>>>>;
#[derive(Clone, Copy)]
pub enum RelayMode {
    Accept,
    ByRecipient,
    LoseAcknowledgement,
    Malformed,
    RejectData,
    RequireAuthentication,
    HoldAcknowledgement,
}
pub struct Relay {
    pub address: String,
    pub delivered: Deliveries,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Relay {
    pub fn wait_for_delivery(&self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while self.delivered.lock().unwrap().is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "relay received no message"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
    pub fn given(mode: RelayMode) -> Self {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let host = if cfg!(target_os = "linux") {
            "justobox-test-host"
        } else {
            "host.docker.internal"
        };
        let address = format!("{host}:{}", listener.local_addr().unwrap().port());
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let (ending, received) = (Arc::clone(&stop), Arc::clone(&delivered));
        let thread = thread::spawn(move || {
            while !ending.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        if let Err(error) = serve(socket, mode, &received) {
                            eprintln!("fake relay: {error}");
                        }
                    }
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Self {
            address,
            delivered,
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
    }
}
fn wire(socket: TcpStream) -> Result<Wire, Box<dyn std::error::Error>> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    socket.set_write_timeout(Some(Duration::from_secs(5)))?;
    let cert = rustls_pemfile::certs(&mut &include_bytes!("../submission_support/cert.pem")[..])
        .collect::<Result<Vec<_>, _>>()?;
    let key =
        rustls_pemfile::private_key(&mut &include_bytes!("../submission_support/key.pem")[..])?
            .unwrap();
    let config = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(cert, key)?;
    Ok(BufReader::new(rustls::StreamOwned::new(
        rustls::ServerConnection::new(Arc::new(config))?,
        socket,
    )))
}
fn answer(wire: &mut Wire, text: &str) -> std::io::Result<()> {
    wire.get_mut().write_all(text.as_bytes())?;
    wire.get_mut().flush()
}
fn line(wire: &mut Wire) -> std::io::Result<String> {
    let mut text = String::new();
    if wire.read_line(&mut text)? == 0 {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(text)
}
fn serve(
    socket: TcpStream,
    mode: RelayMode,
    delivered: &Deliveries,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut wire = wire(socket)?;
    answer(&mut wire, "220 fake relay\r\n")?;
    assert!(line(&mut wire)?.starts_with("EHLO "));
    if matches!(mode, RelayMode::Malformed) {
        return answer(&mut wire, "250-first\r\n550 inconsistent\r\n").map_err(Into::into);
    }
    answer(&mut wire, "250-localhost\r\n250 AUTH LOGIN PLAIN\r\n")?;
    let mut mail = line(&mut wire)?;
    if mail.starts_with("AUTH PLAIN ") {
        answer(&mut wire, "235 Authenticated\r\n")?;
        mail = line(&mut wire)?;
    } else if matches!(mode, RelayMode::RequireAuthentication) {
        return answer(&mut wire, "530 Authenticate\r\n").map_err(Into::into);
    }
    assert_eq!(mail, "MAIL FROM:<one@example.test>\r\n");
    answer(&mut wire, "250 Sender\r\n")?;
    let recipient = line(&mut wire)?;
    if matches!(mode, RelayMode::ByRecipient) && !recipient.contains("good@") {
        let code = if recipient.contains("bad@") {
            "550 Unknown\r\n"
        } else {
            "450 Later\r\n"
        };
        return answer(&mut wire, code).map_err(Into::into);
    }
    answer(&mut wire, "250 Recipient\r\n")?;
    assert_eq!(line(&mut wire)?, "DATA\r\n");
    answer(&mut wire, "354 Data\r\n")?;
    receive(&mut wire, mode, delivered)
}
fn receive(
    wire: &mut Wire,
    mode: RelayMode,
    delivered: &Deliveries,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut bytes = Vec::new();
    loop {
        let text = line(wire)?;
        if text == ".\r\n" {
            break;
        }
        bytes.extend_from_slice(text.strip_prefix('.').unwrap_or(&text).as_bytes());
    }
    if matches!(mode, RelayMode::RejectData) {
        return answer(wire, "554 Rejected\r\n").map_err(Into::into);
    }
    delivered.lock().unwrap().push(bytes);
    if matches!(mode, RelayMode::HoldAcknowledgement) {
        thread::sleep(Duration::from_secs(5));
    }
    if matches!(mode, RelayMode::LoseAcknowledgement) {
        return Ok(());
    }
    answer(wire, "250 Accepted\r\n")?;
    Ok(())
}
