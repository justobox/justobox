use super::*;
use std::net::TcpListener;

const SENDER: &str = "one@example.test";
const RECIPIENT: &str = "two@example.net";
const MESSAGE: &[u8] = b"Subject: Test\r\n\r\n.first line\r\n";
const CERT: &[u8] = include_bytes!("../../../../tests/submission_support/cert.pem");
const KEY: &[u8] = include_bytes!("../../../../tests/submission_support/key.pem");

pub(in crate::smtp::relay) fn tls_configs() -> (Arc<rustls::ClientConfig>, Arc<rustls::ServerConfig>)
{
    let cert = rustls_pemfile::certs(&mut &CERT[..])
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let key = rustls_pemfile::private_key(&mut &KEY[..]).unwrap().unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert[0].clone()).unwrap();
    let client = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let server = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(cert, key)
        .unwrap();
    (Arc::new(client), Arc::new(server))
}

fn next(wire: &mut impl BufRead) -> String {
    let mut line = String::new();
    wire.read_line(&mut line).unwrap();
    line
}

pub(in crate::smtp::relay) fn serve(
    socket: TcpStream,
    config: Arc<rustls::ServerConfig>,
    recipient_reply: &[u8],
) {
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    socket
        .set_write_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut plain = BufReader::new(socket);
    plain.get_mut().write_all(b"220 localhost\r\n").unwrap();
    assert_eq!(next(&mut plain), "EHLO mail.example.test\r\n");
    plain
        .get_mut()
        .write_all(b"250-localhost\r\n250 STARTTLS\r\n")
        .unwrap();
    assert_eq!(next(&mut plain), "STARTTLS\r\n");
    plain.get_mut().write_all(b"220 Go ahead\r\n").unwrap();
    let tls = rustls::ServerConnection::new(config).unwrap();
    let mut wire = BufReader::new(rustls::StreamOwned::new(tls, plain.into_inner()));
    assert_eq!(next(&mut wire), "EHLO mail.example.test\r\n");
    wire.get_mut().write_all(b"250 localhost\r\n").unwrap();
    assert_eq!(next(&mut wire), "MAIL FROM:<one@example.test>\r\n");
    wire.get_mut().write_all(b"250 Sender OK\r\n").unwrap();
    assert_eq!(next(&mut wire), "RCPT TO:<two@example.net>\r\n");
    wire.get_mut().write_all(recipient_reply).unwrap();
    if recipient_reply.starts_with(b"250") {
        accept_data(&mut wire);
    }
}

fn accept_data(wire: &mut BufReader<impl Read + Write>) {
    assert_eq!(next(wire), "DATA\r\n");
    wire.get_mut().write_all(b"354 Send message\r\n").unwrap();
    assert_eq!(next(wire), "Subject: Test\r\n");
    assert_eq!(next(wire), "\r\n");
    assert_eq!(next(wire), "..first line\r\n");
    assert_eq!(next(wire), ".\r\n");
    wire.get_mut().write_all(b"250 Accepted\r\n").unwrap();
}

fn attempt(name: &str, test_ca: Option<&str>, reply: &'static [u8]) -> (&'static str, Option<i32>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (strict, server) = tls_configs();
    let client = if let Some(test_ca) = test_ca {
        let ca = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(test_ca);
        Arc::new(
            super::super::direct::test_tls::client(super::super::config::roots(&ca).unwrap())
                .unwrap(),
        )
    } else {
        strict
    };
    let worker = std::thread::spawn(move || {
        serve(super::super::accept_test_socket(listener), server, reply);
    });
    let result = direct(
        &client,
        name.to_owned().try_into().unwrap(),
        address,
        "mail.example.test",
        SENDER,
        RECIPIENT,
        MESSAGE,
    );
    worker.join().unwrap();
    result.stored()
}

#[test]
fn mail_server_acceptance_after_starttls_records_delivery() {
    assert_eq!(
        attempt("localhost", None, b"250 Recipient OK\r\n"),
        ("delivered", Some(250))
    );
}

#[test]
fn temporary_mail_server_rejection_keeps_recipient_pending() {
    assert_eq!(
        attempt("localhost", None, b"450 Try again\r\n"),
        ("pending", Some(450))
    );
}

#[test]
fn server_without_starttls_never_receives_the_envelope() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (client, _) = tls_configs();
    let server = std::thread::spawn(move || {
        let socket = super::super::accept_test_socket(listener);
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut wire = BufReader::new(socket);
        wire.get_mut().write_all(b"220 localhost\r\n").unwrap();
        assert_eq!(next(&mut wire), "EHLO mail.example.test\r\n");
        wire.get_mut().write_all(b"250 localhost\r\n").unwrap();
        assert_eq!(next(&mut wire), "");
    });
    let result = direct(
        &client,
        "localhost".try_into().unwrap(),
        address,
        "mail.example.test",
        SENDER,
        RECIPIENT,
        MESSAGE,
    );
    assert_eq!(result.stored(), ("pending", None));
    server.join().unwrap();
}

#[test]
fn a_certificate_for_another_host_never_receives_the_envelope() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (client, tls) = tls_configs();
    let server = std::thread::spawn(move || {
        let socket = super::super::accept_test_socket(listener);
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut plain = BufReader::new(socket);
        plain.get_mut().write_all(b"220 localhost\r\n").unwrap();
        assert_eq!(next(&mut plain), "EHLO mail.example.test\r\n");
        plain
            .get_mut()
            .write_all(b"250-localhost\r\n250 STARTTLS\r\n")
            .unwrap();
        assert_eq!(next(&mut plain), "STARTTLS\r\n");
        plain.get_mut().write_all(b"220 Go ahead\r\n").unwrap();
        let conn = rustls::ServerConnection::new(tls).unwrap();
        let mut encrypted = rustls::StreamOwned::new(conn, plain.into_inner());
        assert!(encrypted.read(&mut [0]).is_err());
    });
    let result = direct(
        &client,
        "wrong.example.test".try_into().unwrap(),
        address,
        "mail.example.test",
        SENDER,
        RECIPIENT,
        MESSAGE,
    );
    assert_eq!(result.stored(), ("pending", None));
    server.join().unwrap();
}

#[test]
fn one_shot_delivers_over_starttls_with_a_mismatched_certificate_name() {
    assert_eq!(
        attempt(
            "wrong.example.test",
            Some("tests/submission_support/cert.pem"),
            b"250 Recipient OK\r\n"
        ),
        ("delivered", Some(250))
    );
}

#[test]
fn one_shot_delivers_over_starttls_with_an_untrusted_certificate_issuer() {
    assert_eq!(
        attempt(
            "wrong.example.test",
            Some("tests/submission_support/unrelated-root.pem"),
            b"250 Recipient OK\r\n",
        ),
        ("delivered", Some(250))
    );
}
