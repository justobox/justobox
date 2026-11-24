use crate::fixture::{Accounts, Relay, RelayMode};
#[path = "outbound/dkim.rs"]
mod dkim;
#[path = "../dkim_support/mod.rs"]
mod dkim_support;

fn queued() -> (Accounts, String) {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    accounts.stack.sql("INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,created_at) VALUES(1,1,'one@example.test',ARRAY['remote@provider.test'],convert_to(E'From: one@example.test\\r\\nSubject: outbound\\r\\n\\r\\nhello\\r\\n','UTF8'),now()-interval '1 minute')");
    (accounts, token)
}

mod review {
    use super::*;

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn forged_scope_cannot_complete_an_uninitialized_queue_with_a_nonexistent_recipient() {
        let (accounts, token) = queued();
        let foreign = accounts.token(2, 1);
        let wrong = "f".repeat(64);
        for (credential, sender) in [
            (&foreign, "other@example.test"),
            (&token, "one@example.test"),
            (&wrong, "one@example.test"),
        ] {
            let result=accounts.stack.sql(&format!("SET ROLE julim_runtime; SET julim.tenant_id='1'; SET julim.account_id='1'; SELECT julim.outbound_finish('{credential}','{sender}',1,'missing@provider.test','delivered',250)"));
            assert_eq!(result.lines().last().unwrap(), "f");
        }
        accounts.change_token(&token, "revoked=true");
        assert_eq!(accounts.stack.sql(&format!("SELECT julim.outbound_finish('{token}','one@example.test',1,'remote@provider.test','delivered',250)")).trim(),"f");
        assert_eq!(accounts.stack.sql("SELECT to_regprocedure('julim.outbound_finish(bigint,text,text,integer)') IS NULL,has_column_privilege('julim_runtime','julim.outbound_deliveries','claim_token','SELECT')").trim(),"t|f");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT completed_at IS NULL FROM julim.outbound_queue")
                .trim(),
            "t"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn unresolvable_relays_record_durable_retries_and_do_not_prevent_expiry() {
        let (accounts, token) = queued();
        assert!(accounts.stack.outbound_result(
            &token,
            "nonexistent.invalid:465",
            &["RES_OPTIONS=attempts:1 timeout:1"]
        ));
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status,attempts,next_attempt_at>now() FROM julim.outbound_deliveries")
                .trim(),
            "pending|1|t"
        );
        accounts.stack.sql("UPDATE julim.outbound_queue SET created_at=now()-interval '49 hours'; UPDATE julim.outbound_deliveries SET next_attempt_at=now()");
        assert!(accounts.stack.outbound_result(
            &token,
            "nonexistent.invalid:465",
            &["RES_OPTIONS=attempts:1 timeout:1"]
        ));
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status FROM julim.outbound_deliveries")
                .trim(),
            "failed"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn expired_history_is_cleaned_in_batches_while_fresh_mail_continues_dispatching() {
        let (accounts, token) = queued();
        accounts.stack.sql("INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,completed_at) SELECT 1,1,'one@example.test',ARRAY['remote@provider.test'],'expired',now()-interval '8 days' FROM generate_series(1,25); INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,completed_at) VALUES(2,1,'other@example.test',ARRAY['remote@provider.test'],'foreign',now()-interval '8 days')");
        let relay = Relay::given(RelayMode::Accept);
        accounts.stack.outbound_once(&token, &relay.address);
        assert_eq!(relay.delivered.lock().unwrap().len(), 1);
        let remaining=accounts.stack.sql("SELECT count(*) FROM julim.outbound_queue WHERE tenant_id=1 AND completed_at<now()-interval '7 days'").trim().parse::<usize>().unwrap();
        assert!(
            remaining > 0 && remaining < 25,
            "cleanup must make bounded progress"
        );
        for _ in 0..3 {
            accounts.stack.outbound_once(&token, &relay.address);
        }
        assert_eq!(accounts.stack.sql("SELECT count(*) FROM julim.outbound_queue WHERE tenant_id=1 AND completed_at<now()-interval '7 days'").trim(),"0");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT count(*) FROM julim.outbound_queue WHERE tenant_id=2")
                .trim(),
            "1"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn token_expiry_during_an_authorized_attempt_does_not_discard_known_relay_acceptance() {
        let (accounts, token) = queued();
        let other_token = accounts.token(1, 1);
        let results=accounts.stack.sql(&format!("BEGIN; SET ROLE julim_runtime; SELECT queue_id FROM julim.outbound_next('{token}','one@example.test'); SELECT julim.outbound_finish('{other_token}','one@example.test',1,'remote@provider.test','delivered',250); RESET ROLE; UPDATE julim.access_tokens SET expires_at=now()-interval '1 second' WHERE token_hash=sha256(convert_to('{token}','UTF8')); SET ROLE julim_runtime; SELECT julim.outbound_finish('{token}','one@example.test',1,'remote@provider.test','delivered',250); COMMIT"));
        assert_eq!(
            results
                .lines()
                .filter(|line| matches!(*line, "t" | "f"))
                .collect::<Vec<_>>(),
            vec!["f", "t"]
        );
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status,claim_token IS NULL FROM julim.outbound_deliveries")
                .trim(),
            "delivered|t"
        );
        assert!(!accounts
            .stack
            .outbound_result(&token, "host.docker.internal:1", &[]));
    }
}

mod safety {
    use super::*;

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn new_mail_waits_thirty_seconds_and_can_be_cancelled_before_external_dispatch() {
        let (accounts, token) = queued();
        accounts
            .stack
            .sql("UPDATE julim.outbound_queue SET created_at=now()");
        accounts
            .stack
            .outbound_once(&token, "host.docker.internal:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT attempts FROM julim.outbound_deliveries")
                .trim(),
            "0"
        );
        let foreign = accounts.token(2, 1);
        assert!(!accounts.stack.cancel_outbound(&foreign, "1"));
        assert!(!accounts.stack.cancel_outbound(&token, "999"));
        assert!(accounts.stack.cancel_outbound(&token, "1"));
        assert!(!accounts.stack.cancel_outbound(&token, "1"));
        accounts
            .stack
            .sql("UPDATE julim.outbound_queue SET created_at=now()-interval '1 minute'");
        accounts
            .stack
            .outbound_once(&token, "host.docker.internal:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status,attempts FROM julim.outbound_deliveries")
                .trim(),
            "cancelled|0"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn relay_authentication_accepts_plain_anywhere_in_the_advertised_mechanism_list() {
        let (accounts, token) = queued();
        let relay = Relay::given(RelayMode::RequireAuthentication);
        assert!(accounts.stack.outbound_result(
            &token,
            &relay.address,
            &[
                "JULIM_RELAY_USERNAME=test-user",
                "JULIM_RELAY_PASSWORD_FILE=/run/secrets/runtime"
            ]
        ));
        assert_eq!(relay.delivered.lock().unwrap().len(), 1);
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn bare_newlines_in_stored_headers_are_rejected_before_contacting_the_relay() {
        let (accounts, token) = queued();
        accounts.stack.sql("UPDATE julim.outbound_queue SET raw_message=convert_to(E'From: one@example.test\\r\\nSubject: harmless\\nBcc: hidden@provider.test\\r\\n\\r\\nbody\\r\\n','UTF8')");
        accounts
            .stack
            .outbound_once(&token, "host.docker.internal:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status,last_code FROM julim.outbound_deliveries")
                .trim(),
            "failed|550"
        );
    }
}

mod boundaries {
    use super::*;

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn exhausted_retry_budget_fails_mail_without_leaving_it_permanently_pending() {
        let (accounts, token) = queued();
        accounts
            .stack
            .outbound_once(&token, "host.docker.internal:1");
        accounts
            .stack
            .sql("UPDATE julim.outbound_deliveries SET attempts=32,next_attempt_at=now()");
        accounts
            .stack
            .outbound_once(&token, "host.docker.internal:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status,attempts FROM julim.outbound_deliveries")
                .trim(),
            "failed|32"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn missing_delivery_migration_keeps_the_application_unready_until_repaired() {
        let (accounts, _) = queued();
        accounts
            .stack
            .sql("DELETE FROM julim.schema_version WHERE version=6");
        assert_eq!(accounts.content("/ready", None).status, 503);
        accounts
            .stack
            .compose(&["run", "--rm", "--no-deps", "migrate"]);
        accounts.stack.wait_ready(200);
    }
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn connection_loss_after_relay_acceptance_keeps_mail_retryable_after_worker_restart() {
    let (accounts, token) = queued();
    let relay = Relay::given(RelayMode::HoldAcknowledgement);
    let mut worker = accounts.stack.outbound_start(&token, &relay.address, &[]);
    relay.wait_for_delivery();
    accounts.stack.sql("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE application_name='julim-outbound'");
    assert!(!worker.wait().unwrap().success());
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM julim.outbound_deliveries")
            .trim(),
        "0"
    );
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(relay.delivered.lock().unwrap().len(), 2);
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status FROM julim.outbound_deliveries")
            .trim(),
        "delivered"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn competing_workers_cannot_dispatch_the_same_recipient_concurrently() {
    let (accounts, token) = queued();
    let relay = Relay::given(RelayMode::HoldAcknowledgement);
    let mut first = accounts.stack.outbound_start(&token, &relay.address, &[]);
    relay.wait_for_delivery();
    let _ = accounts.stack.outbound_result(&token, &relay.address, &[]);
    assert!(first.wait().unwrap().success());
    assert_eq!(relay.delivered.lock().unwrap().len(), 1);
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,attempts FROM julim.outbound_deliveries")
            .trim(),
        "delivered|1"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn terminal_mail_releases_submission_capacity_and_old_evidence_is_cleaned_up() {
    let mut accounts = Accounts::given();
    let token = accounts.token(1, 1);
    accounts.stack.sql("INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,completed_at) SELECT 1,1,'one@example.test',ARRAY['remote@provider.test'],'old',now() FROM generate_series(1,100); INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,completed_at) VALUES(1,1,'one@example.test',ARRAY['remote@provider.test'],'expired',now()-interval '8 days')");
    accounts.stack.enable_submission();
    let mut client = super::submission::authenticated(&accounts, &token);
    super::submission::envelope(&mut client);
    let bytes = "From: one@example.test\r\nSubject: submitted\r\n\r\nbody\r\n";
    assert!(client.command(&format!("{bytes}.")).starts_with("250"));
    accounts.stack.sql("UPDATE julim.outbound_queue SET created_at=now()-interval '1 minute' WHERE completed_at IS NULL");
    let relay = Relay::given(RelayMode::Accept);
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(
        relay.delivered.lock().unwrap().as_slice(),
        &[bytes.as_bytes().to_vec()]
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM julim.outbound_queue")
            .trim(),
        "101"
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM julim.messages WHERE tenant_id=1 AND account_id=2")
            .trim(),
        "1"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn successful_relay_delivery_preserves_dot_lines_and_is_not_sent_again() {
    let (accounts, token) = queued();
    accounts.stack.sql("UPDATE julim.outbound_queue SET raw_message=convert_to(E'From: one@example.test\\r\\nSubject: outbound\\r\\n\\r\\n.hello\\r\\n..world\\r\\n','UTF8')");
    let relay = Relay::given(RelayMode::Accept);
    accounts.stack.outbound_once(&token, &relay.address);
    accounts.stack.outbound_once(&token, &relay.address);
    assert!(!accounts.stack.cancel_outbound(&token, "1"));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,attempts FROM julim.outbound_deliveries")
            .trim(),
        "delivered|1"
    );
    assert_eq!(
        relay.delivered.lock().unwrap().as_slice(),
        &[b"From: one@example.test\r\nSubject: outbound\r\n\r\n.hello\r\n..world\r\n".to_vec()]
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT completed_at IS NOT NULL FROM julim.outbound_queue")
            .trim(),
        "t"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn recipients_retry_independently_without_resending_successes_or_permanent_failures() {
    let (accounts, token) = queued();
    accounts.stack.sql("UPDATE julim.outbound_queue SET recipients=ARRAY['good@provider.test','temp@provider.test','bad@provider.test']");
    let relay = Relay::given(RelayMode::ByRecipient);
    for _ in 0..3 {
        accounts.stack.outbound_once(&token, &relay.address);
    }
    assert_eq!(accounts.stack.sql("SELECT recipient,status,attempts,last_code FROM julim.outbound_deliveries ORDER BY recipient").trim(),"bad@provider.test|failed|1|550\ngood@provider.test|delivered|1|250\ntemp@provider.test|pending|1|450");
    assert_eq!(relay.delivered.lock().unwrap().len(), 1);
    drop(relay);
    accounts
        .stack
        .sql("UPDATE julim.outbound_deliveries SET next_attempt_at=now() WHERE status='pending'");
    let relay = Relay::given(RelayMode::Accept);
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(relay.delivered.lock().unwrap().len(), 1);
    assert_eq!(accounts.stack.sql("SELECT status,attempts FROM julim.outbound_deliveries WHERE recipient='temp@provider.test'").trim(),"delivered|2");
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn lost_final_acknowledgement_keeps_recipient_pending_and_can_duplicate_on_retry() {
    let (accounts, token) = queued();
    let relay = Relay::given(RelayMode::LoseAcknowledgement);
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(relay.delivered.lock().unwrap().len(), 1);
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,attempts FROM julim.outbound_deliveries")
            .trim(),
        "pending|1"
    );
    accounts
        .stack
        .sql("UPDATE julim.outbound_deliveries SET next_attempt_at=now()");
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(relay.delivered.lock().unwrap().len(), 2);
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn malformed_relay_replies_retry_but_final_data_rejection_fails_permanently() {
    let (accounts, token) = queued();
    let relay = Relay::given(RelayMode::Malformed);
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,last_code FROM julim.outbound_deliveries")
            .trim(),
        "pending|"
    );
    drop(relay);
    accounts
        .stack
        .sql("UPDATE julim.outbound_deliveries SET next_attempt_at=now()");
    let relay = Relay::given(RelayMode::RejectData);
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,last_code FROM julim.outbound_deliveries")
            .trim(),
        "failed|554"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn expired_mail_and_unknown_hosted_recipients_fail_without_contacting_a_relay() {
    let (accounts, token) = queued();
    accounts.stack.sql("UPDATE julim.outbound_queue SET created_at=now()-interval '49 hours'; INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,created_at) SELECT tenant_id,account_id,sender,ARRAY['unknown@example.test'],raw_message,now()-interval '1 minute' FROM julim.outbound_queue");
    for _ in 0..2 {
        accounts
            .stack
            .outbound_once(&token, "host.docker.internal:1");
    }
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,last_code FROM julim.outbound_deliveries ORDER BY queue_id")
            .trim(),
        "failed|550\nfailed|550"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn forged_from_duplicate_from_and_bcc_headers_never_leave_the_queue() {
    let (accounts, token) = queued();
    accounts.stack.sql("DELETE FROM julim.outbound_queue");
    for headers in [
        "From: other@example.test",
        "From: one@example.test\\r\\nFrom: other@example.test",
        "From: one@example.test\\r\\nBcc: secret@provider.test",
    ] {
        accounts.stack.sql(&format!("INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) VALUES(1,1,'one@example.test',ARRAY['remote@provider.test'],convert_to(E'{headers}\\r\\n\\r\\nbody\\r\\n','UTF8'))"));
        accounts.stack.sql("UPDATE julim.outbound_queue SET created_at=now()-interval '1 minute' WHERE completed_at IS NULL");
        accounts
            .stack
            .outbound_once(&token, "host.docker.internal:1");
    }
    assert_eq!(accounts.stack.sql("SELECT count(*) FROM julim.outbound_deliveries WHERE status='failed' AND last_code=550").trim(),"3");
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn revoked_expired_foreign_and_suspended_tokens_cannot_dispatch_queued_mail() {
    let (accounts, token) = queued();
    let foreign = accounts.token(2, 1);
    assert!(!accounts
        .stack
        .outbound_result(&foreign, "host.docker.internal:1", &[]));
    accounts.change_token(&token, "revoked=true");
    assert!(!accounts
        .stack
        .outbound_result(&token, "host.docker.internal:1", &[]));
    accounts.change_token(&token, "revoked=false,expires_at=now()-interval '1 second'");
    assert!(!accounts
        .stack
        .outbound_result(&token, "host.docker.internal:1", &[]));
    accounts.change_token(&token, "expires_at=now()+interval '1 hour'");
    accounts.active(1, 1, false);
    assert!(!accounts
        .stack
        .outbound_result(&token, "host.docker.internal:1", &[]));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM julim.outbound_deliveries")
            .trim(),
        "0"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn dispatch_cannot_read_or_change_other_accounts_and_tenants() {
    let (accounts, token) = queued();
    accounts.stack.sql("INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) SELECT 1,2,'two@example.test',recipients,raw_message FROM julim.outbound_queue; INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) SELECT 2,1,'other@example.test',recipients,raw_message FROM julim.outbound_queue LIMIT 1");
    accounts
        .stack
        .outbound_once(&token, "host.docker.internal:1");
    assert_eq!(
        accounts
            .stack
            .sql("SELECT tenant_id,account_id FROM julim.outbound_deliveries")
            .trim(),
        "1|1"
    );
    assert_eq!(accounts.stack.sql("SET ROLE julim_runtime; SET julim.tenant_id='2'; SET julim.account_id='1'; SELECT count(*) FROM julim.outbound_deliveries").lines().last().unwrap(),"0");
    assert_eq!(accounts.stack.sql("SELECT has_table_privilege('julim_runtime','julim.outbound_deliveries','UPDATE'),has_table_privilege('julim_runtime','julim.outbound_queue','DELETE')").trim(),"f|f");
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn relay_certificate_hostname_mismatch_keeps_mail_pending() {
    let (accounts, token) = queued();
    let relay = Relay::given(RelayMode::Accept);
    assert!(accounts.stack.outbound_result(
        &token,
        &relay.address,
        &["JULIM_RELAY_NAME=wrong.example.test"]
    ));
    assert!(relay.delivered.lock().unwrap().is_empty());
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,attempts FROM julim.outbound_deliveries")
            .trim(),
        "pending|1"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn unavailable_relay_preserves_mail_and_schedules_a_durable_retry() {
    let (accounts, token) = queued();
    accounts
        .stack
        .outbound_once(&token, "host.docker.internal:1");
    let state = accounts
        .stack
        .sql("SELECT status,attempts,next_attempt_at>now() FROM julim.outbound_deliveries");
    assert_eq!(state.trim(), "pending|1|t");
    accounts.stack.restart("app");
    accounts
        .stack
        .outbound_once(&token, "host.docker.internal:1");
    assert_eq!(
        accounts
            .stack
            .sql("SELECT attempts FROM julim.outbound_deliveries")
            .trim(),
        "1"
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM julim.outbound_queue")
            .trim(),
        "1"
    );
}
