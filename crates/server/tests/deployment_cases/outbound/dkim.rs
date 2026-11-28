use super::*;
use justobox_server::smtp::relay::dkim::Signer;

const ENABLED: &[&str] = &[
    "JUSTOBOX_DKIM_SELECTOR=nov2026",
    "JUSTOBOX_DKIM_KEY_FILE=/run/dkim-key.pem",
];

#[test]
#[ignore = "owns an isolated Compose project"]
fn configured_worker_signs_relay_mail_while_retaining_immutable_queue_bytes() {
    let (accounts, token) = queued();
    let relay = Relay::given(RelayMode::Accept);
    assert!(accounts
        .stack
        .outbound_result(&token, &relay.address, ENABLED));
    let signer = Signer::load(
        "one@example.test",
        "nov2026",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/submission_support/key.pem"
        ),
    )
    .unwrap();
    let messages = relay.delivered.lock().unwrap();
    assert!(messages[0].starts_with(b"DKIM-Signature:"));
    assert!(dkim_support::verifies(&messages[0], &signer.dns_record()));
    assert_eq!(accounts.stack.sql("SELECT left(convert_from(raw_message,'UTF8'),5),status FROM justobox.outbound_queue JOIN justobox.outbound_deliveries ON queue_id=outbound_queue.id").trim(), "From:|delivered");
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn invalid_or_partial_dkim_configuration_pauses_mail_until_operator_recovery() {
    let (accounts, token) = queued();
    let relay = Relay::given(RelayMode::Accept);
    for config in [
        vec!["JUSTOBOX_DKIM_SELECTOR=nov2026"],
        vec!["JUSTOBOX_DKIM_KEY_FILE=/run/dkim-key.pem"],
        vec![
            "JUSTOBOX_DKIM_SELECTOR=nov2026",
            "JUSTOBOX_DKIM_KEY_FILE=/missing-key",
        ],
    ] {
        assert!(!accounts
            .stack
            .outbound_result(&token, &relay.address, &config));
    }
    assert!(relay.delivered.lock().unwrap().is_empty());
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_deliveries")
            .trim(),
        "0"
    );
    assert!(accounts
        .stack
        .outbound_result(&token, &relay.address, ENABLED));
    assert_eq!(relay.delivered.lock().unwrap().len(), 1);
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn lost_acknowledgement_retries_signed_mail_after_worker_restart_with_a_new_selector() {
    let (accounts, token) = queued();
    let first = Relay::given(RelayMode::LoseAcknowledgement);
    assert!(accounts
        .stack
        .outbound_result(&token, &first.address, ENABLED));
    assert!(first.delivered.lock().unwrap()[0].starts_with(b"DKIM-Signature:"));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
            .trim(),
        "pending|1"
    );
    accounts
        .stack
        .sql("UPDATE justobox.outbound_deliveries SET next_attempt_at=now()");
    let next = Relay::given(RelayMode::Accept);
    assert!(accounts.stack.outbound_result(
        &token,
        &next.address,
        &[
            "JUSTOBOX_DKIM_SELECTOR=next2026",
            "JUSTOBOX_DKIM_KEY_FILE=/run/dkim-key.pem",
        ]
    ));
    let received = next.delivered.lock().unwrap();
    assert!(String::from_utf8_lossy(&received[0]).contains("s=next2026;"));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
            .trim(),
        "delivered|2"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn unsupported_signing_headers_fail_locally_without_transmitting_unsigned_mail() {
    let (accounts, token) = queued();
    accounts.stack.sql("UPDATE justobox.outbound_queue SET raw_message=convert_to(E'From: one@example.test\\r\\n'||repeat(E'X-Test: value\\r\\n',128)||E'\\r\\nbody\\r\\n','UTF8')");
    let relay = Relay::given(RelayMode::Accept);
    assert!(accounts
        .stack
        .outbound_result(&token, &relay.address, ENABLED));
    assert!(relay.delivered.lock().unwrap().is_empty());
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,last_code FROM justobox.outbound_deliveries")
            .trim(),
        "failed|550"
    );
}
