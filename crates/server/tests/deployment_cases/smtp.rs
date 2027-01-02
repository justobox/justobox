use crate::fixture::{SmtpMailbox, Stack};
use std::io::Write;
use std::io::{BufRead, BufReader, Read};
use std::net::Shutdown;
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn inline_spam_check_records_the_verdict_and_delivers_unchecked_on_outage() {
    let listener = TcpListener::bind("0.0.0.0:0").unwrap();
    let host = if cfg!(target_os = "linux") {
        "justobox-test-host"
    } else {
        "host.docker.internal"
    };
    let origin = format!("http://{host}:{}", listener.local_addr().unwrap().port());
    let mailbox = SmtpMailbox::with_stack(Stack::start_with_rspamd(origin));
    let scanner = std::thread::spawn(move || reply_to_scan(listener));

    mailbox.delivered();
    assert_eq!(scanner.join().unwrap(), mailbox.message);
    mailbox.delivered();

    let results = mailbox.stack.sql(
        "SELECT result->>'status', result->>'action'
         FROM justobox.inbound_spam_results ORDER BY message_id",
    );
    assert_eq!(
        results.lines().collect::<Vec<_>>(),
        ["checked|reject", "unchecked|"]
    );
    assert_eq!(mailbox.copies(3, 1), 2);
}

fn reply_to_scan(listener: TcpListener) -> Vec<u8> {
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut socket = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline, "scanner received no request");
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("scanner listener failed: {error}"),
        }
    };
    socket.set_nonblocking(false).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let bytes = scan_body(&mut socket);
    let response = r#"{"score":12,"action":"reject","symbols":{}}"#;
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{response}",
        response.len()
    )
    .unwrap();
    bytes
}

fn scan_body(socket: &mut TcpStream) -> Vec<u8> {
    let mut reader = BufReader::new(socket);
    let mut length = None;
    loop {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = Some(value.trim().parse().unwrap());
        }
    }
    let mut bytes = vec![0; length.expect("scanner request content length")];
    reader.read_exact(&mut bytes).unwrap();
    bytes
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_mail_with_an_attachment_is_acknowledged_the_original_bytes_are_readable() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    assert!(connection.greeting.starts_with(b"220"));
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    assert!(connection.send(&mailbox.message).starts_with(b"250"));
    assert_eq!(mailbox.copies(3, 1), 1);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_an_unknown_or_disabled_recipient_is_supplied_relay_is_denied() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    for recipient in [&b"unknown@external.test"[..], b"disabled-smtp@example.test"] {
        assert!(connection.envelope(recipient).starts_with(b"550"));
        assert!(connection.command(b"DATA").starts_with(b"503"));
    }
    assert_eq!(mailbox.copies(3, 1), 0);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_data_arrives_before_an_envelope_it_is_rejected() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    for command in [
        &b"DATA"[..],
        b"RCPT TO:<smtp@example.test>",
        b"MAIL FROM:<>",
    ] {
        assert!(connection.command(command).starts_with(b"503"));
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_oversized_mail_is_declared_it_is_rejected_before_upload() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    connection.command(b"EHLO client.test");
    assert!(connection
        .command(b"MAIL FROM:<> SIZE=35000001")
        .starts_with(b"552"));
    assert!(connection.command(b"DATA").starts_with(b"503"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_commands_are_oversized_or_use_bare_lf_the_connection_is_closed() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    connection
        .socket
        .write_all(&[vec![b'X'; 513], b"\r\n".to_vec()].concat())
        .unwrap();
    assert!(connection.reply().starts_with(b"500"));
    let mut bare = mailbox.conversation();
    bare.socket.write_all(b"EHLO client.test\n").unwrap();
    assert!(bare.reply().starts_with(b"500"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_data_has_oversized_lines_or_non_smtp_bytes_no_mail_is_stored() {
    let mailbox = SmtpMailbox::given();
    for line in [vec![b'x'; 1001], b"a\0b".to_vec(), vec![255]] {
        let mut connection = mailbox.conversation();
        assert!(connection
            .envelope(b"smtp@example.test")
            .starts_with(b"250"));
        connection.begin_data();
        connection
            .socket
            .write_all(&[line, b"\r\n.\r\n".to_vec()].concat())
            .unwrap();
        let reply = connection.reply();
        assert!(reply.starts_with(b"552") || reply.starts_with(b"554"));
    }
    assert_eq!(mailbox.copies(3, 1), 0);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_envelope_is_reset_or_hello_is_repeated_data_requires_new_recipients() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    for reset in [&b"RSET"[..], b"HELO client.test", b"EHLO client.test"] {
        assert!(connection
            .envelope(b"smtp@example.test")
            .starts_with(b"250"));
        assert!(connection.command(reset).starts_with(b"250"));
        assert!(connection.command(b"DATA").starts_with(b"503"));
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_recipient_limit_is_reached_additional_recipients_are_rejected() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    for _ in 0..99 {
        assert!(connection
            .command(b"RCPT TO:<smtp@example.test>")
            .starts_with(b"250"));
    }
    assert!(connection
        .command(b"RCPT TO:<smtp@example.test>")
        .starts_with(b"452"));
    assert!(connection.send(&mailbox.message).starts_with(b"250"));
    assert_eq!(mailbox.copies(3, 1), 1);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_session_exceeds_the_command_budget_it_is_closed() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    for _ in 0..200 {
        assert!(connection.command(b"NOOP").starts_with(b"250"));
    }
    assert!(connection.reply().starts_with(b"421"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_data_stalls_the_server_returns_a_temporary_failure() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    connection.begin_data();
    connection.socket.write_all(b"incomplete").unwrap();
    assert!(connection.reply().starts_with(b"421"));
    assert_eq!(mailbox.copies(3, 1), 0);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_command_stalls_the_server_closes_the_connection() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    connection.socket.write_all(b"EHLO partial").unwrap();
    assert!(connection.reply().starts_with(b"421"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_message_bytes_exceed_the_limit_no_delivery_is_committed() {
    let mailbox = SmtpMailbox::given();
    let original = mailbox.stack.sql("SELECT count(*) FROM justobox.messages");
    let mut connection = mailbox.conversation();
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    connection.begin_data();
    let line = [vec![b'x'; 998], b"\r\n".to_vec()].concat();
    connection
        .socket
        .write_all(&[line.repeat(10486), b".\r\n".to_vec()].concat())
        .unwrap();
    assert!(connection.reply().starts_with(b"552"));
    assert_eq!(
        mailbox.stack.sql("SELECT count(*) FROM justobox.messages"),
        original
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_another_tenant_guesses_accepted_mail_it_cannot_read_the_bytes() {
    let mailbox = SmtpMailbox::given();
    mailbox.delivered();
    assert_eq!(mailbox.copies(3, 1), 1);
    assert_eq!(mailbox.copies(4, 1), 0);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_client_disconnects_during_data_no_partial_mail_is_retained() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    connection.begin_data();
    connection.socket.write_all(&mailbox.message).unwrap();
    connection.socket.shutdown(Shutdown::Write).unwrap();
    assert!(connection.reply().starts_with(b"421"));
    assert_eq!(mailbox.copies(3, 1), 0);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_mail_paths_or_extensions_are_invalid_the_envelope_is_rejected() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    connection.command(b"EHLO client.test");
    for argument in [
        &b"FROM:sender@example.test"[..],
        b"FROM:<a..b@example.test>",
        b"FROM:<sender@example.test>ignored",
        b"FROM:<> SIZE=bad",
    ] {
        assert!(connection
            .command(&[b"MAIL ", argument].concat())
            .starts_with(b"501"));
    }
    assert!(connection
        .command(b"MAIL FROM:<> BODY=8BITMIME")
        .starts_with(b"555"));
    assert!(connection.command(b"AUTH LOGIN").starts_with(b"502"));
    assert!(connection.command(b"STARTTLS").starts_with(b"502"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_null_sender_and_mixed_case_commands_are_used_local_mail_is_delivered() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    for command in [
        b"ehlo client.test".as_slice(),
        b"mail from:<> size=1024",
        b"rcpt to:<smtp@EXAMPLE.TEST>",
    ] {
        assert!(connection.command(command).starts_with(b"250"));
    }
    assert!(connection.send(&mailbox.message).starts_with(b"250"));
    assert!(connection.command(b"DATA").starts_with(b"503"));
    assert!(connection.command(b"QUIT").starts_with(b"221"));
    assert_eq!(mailbox.copies(3, 1), 1);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_recipient_is_disabled_after_rcpt_the_final_delivery_is_not_confirmed() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    mailbox
        .stack
        .sql("UPDATE justobox.accounts SET active=false WHERE address='smtp@example.test'");
    assert!(connection.send(&mailbox.message).starts_with(b"451"));
    assert_eq!(mailbox.copies(3, 1), 0);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_data_uses_bare_lf_command_like_content_cannot_escape_the_message() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    connection.begin_data();
    connection
        .socket
        .write_all(b"Subject: bad\n.\nMAIL FROM:<>\r\n")
        .unwrap();
    assert!(connection.reply().starts_with(b"552"));
    assert_eq!(mailbox.copies(3, 1), 0);
}
