#[path = "../submission_support/mod.rs"]
#[allow(dead_code)]
mod tls;
use crate::fixture::Accounts;
use base64::{engine::general_purpose::STANDARD, Engine};
pub(super) fn authenticated(accounts: &Accounts, token: &str) -> tls::Client {
    let (client, reply) = login(accounts, token);
    assert!(reply.starts_with("235"));
    client
}
fn login(accounts: &Accounts, token: &str) -> (tls::Client, String) {
    let mut client = tls::Client::at(accounts.stack.port("submission", "2465"));
    client.command("EHLO localhost");
    let credentials = STANDARD.encode(format!("\0one@example.test\0{token}"));
    let reply = client.command(&format!("AUTH PLAIN {credentials}"));
    (client, reply)
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn foreign_expired_and_suspended_credentials_cannot_authenticate_submission() {
    let mut accounts = Accounts::given();
    accounts.stack.enable_submission();
    for (tenant, account) in [(1, 2), (2, 1)] {
        let token = accounts.token(tenant, account);
        assert!(login(&accounts, &token).1.starts_with("535"));
    }
    let token = accounts.token(1, 1);
    accounts.change_token(&token, "expires_at=now()-interval '1 second'");
    assert!(login(&accounts, &token).1.starts_with("535"));
    let token = accounts.token(1, 1);
    accounts.active(1, 1, false);
    assert!(login(&accounts, &token).1.starts_with("535"));
}
pub(super) fn envelope(client: &mut tls::Client) {
    assert!(client
        .command("MAIL FROM:<one@example.test>")
        .starts_with("250"));
    assert!(client
        .command("RCPT TO:<two@example.test>")
        .starts_with("250"));
    assert!(client
        .command("RCPT TO:<remote@provider.test>")
        .starts_with("250"));
    assert!(client.command("DATA").starts_with("354"));
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn authenticated_submission_reports_temporary_mail_failure_and_recovers_after_database_outage() {
    let mut accounts = Accounts::given();
    accounts.stack.enable_submission();
    let token = accounts.token(1, 1);
    let mut client = authenticated(&accounts, &token);
    accounts.stack.compose(&["stop", "db"]);
    let reply = client.command("MAIL FROM:<one@example.test>");
    accounts.stack.restart("db");
    client = authenticated(&accounts, &token);
    assert!(
        reply.starts_with("454"),
        "expected temporary failure, got {reply}"
    );
    assert!(client
        .command("MAIL FROM:<one@example.test>")
        .starts_with("250"));
}
#[test]
#[ignore = "owns an isolated Compose project"]
fn submitted_mail_is_delivered_locally_and_queued_durably_for_remote_recipients() {
    let mut accounts = Accounts::given();
    accounts.stack.enable_submission();
    let token = accounts.token(1, 1);
    let mut client = authenticated(&accounts, &token);
    assert!(client
        .command("MAIL FROM:<two@example.test>")
        .starts_with("553"));
    envelope(&mut client);
    assert!(client
        .command("Subject: submitted\r\n\r\nhello\r\n.")
        .starts_with("250"));
    let queued = accounts.stack.sql(
        "SELECT sender || ':' || array_to_string(recipients,',') FROM justobox.outbound_queue",
    );
    assert_eq!(queued.trim(), "one@example.test:remote@provider.test");
    assert_queued_bytes(&accounts);
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.messages WHERE tenant_id=1 AND account_id=2")
            .trim(),
        "1"
    );
    accounts
        .stack
        .compose(&["kill", "-s", "SIGKILL", "submission"]);
    accounts.stack.restart("submission");
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "1"
    );
    assert_eq!(accounts.stack.sql("SET ROLE justobox_runtime; SET justobox.tenant_id='2'; SET justobox.account_id='1'; SELECT count(*) FROM justobox.outbound_queue").lines().last().unwrap(), "0");
}
fn assert_queued_bytes(accounts: &Accounts) {
    let expected: String = b"Subject: submitted\r\n\r\nhello\r\n"
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        accounts
            .stack
            .sql("SELECT encode(raw_message,'hex') FROM justobox.outbound_queue")
            .trim(),
        expected
    );
}
#[test]
#[ignore = "owns an isolated Compose project"]
fn revocation_before_data_commit_rejects_the_whole_submission() {
    let mut accounts = Accounts::given();
    accounts.stack.enable_submission();
    let token = accounts.token(1, 1);
    let mut client = authenticated(&accounts, &token);
    envelope(&mut client);
    accounts.change_token(&token, "revoked=true");
    assert!(client
        .command("Subject: revoked\r\n\r\nhello\r\n.")
        .starts_with("451"));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "0"
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.messages")
            .trim(),
        "0"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn full_outbound_queue_rejects_submission_without_partial_local_delivery() {
    let mut accounts = Accounts::given();
    accounts.stack.enable_submission();
    let token = accounts.token(1, 1);
    accounts.stack.sql("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) SELECT 1,1,'one@example.test',ARRAY['remote@provider.test'],'queued' FROM generate_series(1,100)");
    let mut client = authenticated(&accounts, &token);
    envelope(&mut client);
    assert!(client
        .command("Subject: full\r\n\r\nhello\r\n.")
        .starts_with("451"));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.messages")
            .trim(),
        "0"
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "100"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn disabled_local_recipient_is_not_queued_as_external_mail() {
    let mut accounts = Accounts::given();
    accounts.stack.enable_submission();
    let token = accounts.token(1, 1);
    let mut client = authenticated(&accounts, &token);
    envelope(&mut client);
    accounts.active(1, 2, false);
    assert!(client
        .command("Subject: disabled\r\n\r\nhello\r\n.")
        .starts_with("451"));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "0"
    );
}
