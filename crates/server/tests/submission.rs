mod submission_support;
use submission_support::Submission;

#[test]
fn trickling_tls_handshake_bytes_cannot_extend_the_handshake_deadline() {
    let service = Submission::start();
    assert!(service.trickled_handshake_closes());
}

#[test]
fn plaintext_clients_cannot_receive_an_smtp_greeting_or_authenticate() {
    let service = Submission::start();
    let reply = service.plaintext_reply();
    assert!(!reply.starts_with(b"220"));
    assert!(!reply.starts_with(b"235"));
    assert!(service.connect().command("QUIT").starts_with("221"));
}

#[test]
fn submission_requires_authentication_before_accepting_mail() {
    let service = Submission::start();
    let mut client = service.connect();
    assert!(client.command("EHLO localhost").contains("AUTH PLAIN"));
    assert!(client
        .command("MAIL FROM:<one@example.test>")
        .starts_with("530"));
    assert!(client.command("AUTH PLAIN !!!").starts_with("501"));
    assert!(client.command("QUIT").starts_with("221"));
}

#[test]
fn submission_fails_closed_when_authentication_storage_is_unavailable() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let service = Submission::start();
    let mut client = service.connect();
    client.command("EHLO localhost");
    let credentials = STANDARD.encode(format!("\0one@example.test\0{}", "a".repeat(64)));
    assert!(client
        .command(&format!("AUTH PLAIN {credentials}"))
        .starts_with("454"));
    assert!(client
        .command("MAIL FROM:<one@example.test>")
        .starts_with("530"));
}
