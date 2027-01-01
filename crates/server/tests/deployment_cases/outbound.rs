use crate::fixture::{Accounts, Relay, RelayMode};
#[path = "outbound/dkim.rs"]
mod dkim;
#[path = "../dkim_support/mod.rs"]
mod dkim_support;

fn queued() -> (Accounts, String) {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    accounts.stack.sql("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,created_at) VALUES(1,1,'one@example.test',ARRAY['remote@provider.test'],convert_to(E'From: one@example.test\\r\\nSubject: outbound\\r\\n\\r\\nhello\\r\\n','UTF8'),now()-interval '1 minute')");
    (accounts, token)
}

mod review {
    use super::*;

    // psql's extended-query protocol binds these as values. Escape its
    // meta-command argument syntax before writing the batch to stdin.
    fn bind_text(statement: &str, values: &[&str]) -> String {
        let mut batch = format!("{statement}\n\\bind");
        for value in values {
            assert!(!value.contains('\0'), "PostgreSQL text cannot contain NUL");
            let argument = value
                .replace('\\', "\\\\")
                .replace('\'', "\\'")
                .replace('\n', "\\n")
                .replace('\r', "\\r");
            batch.push_str(&format!(" '{argument}'"));
        }
        batch.push_str("\n\\g\n");
        batch
    }

    #[test]
    fn relay_test_values_keep_quotes_and_newlines_inside_psql_arguments() {
        assert_eq!(
            bind_text("SELECT $1", &["O'Neil\\mail\nnext"]),
            "SELECT $1\n\\bind 'O\\'Neil\\\\mail\\nnext'\n\\g\n"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn relay_workflow_runs_without_database_functions() {
        let (accounts, _) = queued();
        assert_eq!(
            accounts.stack.sql("SELECT count(*) FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname='justobox' AND p.proname IN ('outbound_maintain','outbound_next','outbound_finish','outbound_cancel')").trim(),
            "0"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn queue_writes_require_current_transaction_authorization_for_the_account() {
        let (accounts, token) = queued();
        let foreign = accounts.token(2, 1);
        let quoted = "O'Neil\\mail\nnext";
        assert_eq!(
            accounts
                .stack
                .sql(&bind_text("SELECT $1::text", &[quoted]))
                .trim_end(),
            quoted
        );
        for (credential, sender, expected) in [
            (foreign.as_str(), "other@example.test", "t"),
            (token.as_str(), "one@example.test", "t"),
            (quoted, "one@example.test", "f"),
        ] {
            assert_eq!(
                probe_write_scope(&accounts, credential, sender),
                [expected, "0"]
            );
        }
        accounts.change_token(&token, "revoked=true");
        assert_eq!(
            probe_write_scope(&accounts, &token, "one@example.test"),
            ["f", "0"]
        );
        assert_eq!(
            accounts
                .stack
                .sql("SELECT completed_at IS NULL FROM justobox.outbound_queue")
                .trim(),
            "t"
        );
    }

    fn probe_write_scope(accounts: &Accounts, credential: &str, sender: &str) -> Vec<String> {
        // A different tenant's grant cannot authorize writes to this account.
        // An own-account grant expires at transaction end.
        let after_authorizing = if sender == "one@example.test" {
            "COMMIT; BEGIN;\n"
        } else {
            ""
        };
        accounts.stack.sql(&[
            "BEGIN; SET ROLE justobox_runtime;\n".into(),
            bind_text("SELECT justobox.outbound_authorize($1,$2)", &[credential, sender]),
            after_authorizing.into(),
            "SET justobox.tenant_id='1'; SET justobox.account_id='1';
            WITH changed AS (UPDATE justobox.outbound_queue SET completed_at=now() WHERE id=1 RETURNING id)
            SELECT count(*) FROM changed; ROLLBACK;\n".into(),
        ].concat()).lines().filter(|v| matches!(*v, "t" | "f" | "0")).map(str::to_owned).collect()
    }
    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn cancellation_preserves_delivered_recipients_and_cancels_each_pending_address_once() {
        let (accounts, token) = queued();
        accounts.stack.sql("UPDATE justobox.outbound_queue SET recipients=ARRAY['a@provider.test','b@provider.test','b@provider.test']");
        let relay = Relay::given(RelayMode::Accept);
        accounts.stack.outbound_once(&token, &relay.address);
        assert_eq!(relay.delivered.lock().unwrap().len(), 1);
        assert!(accounts.stack.cancel_outbound(&token, "1"));
        assert_eq!(
            accounts.stack.sql(
                "SELECT recipient,status FROM justobox.outbound_deliveries ORDER BY recipient"
            ),
            "a@provider.test|delivered\nb@provider.test|cancelled\n"
        );
        assert_eq!(
            accounts
                .stack
                .sql("SELECT completed_at IS NOT NULL FROM justobox.outbound_queue")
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
                .sql("SELECT status,attempts,next_attempt_at>now() FROM justobox.outbound_deliveries")
                .trim(),
            "pending|1|t"
        );
        accounts.stack.sql("UPDATE justobox.outbound_queue SET created_at='-infinity'; UPDATE justobox.outbound_deliveries SET next_attempt_at=now()");
        assert!(accounts.stack.outbound_result(
            &token,
            "nonexistent.invalid:465",
            &["RES_OPTIONS=attempts:1 timeout:1"]
        ));
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status FROM justobox.outbound_deliveries")
                .trim(),
            "failed"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn expired_history_is_cleaned_in_batches_while_fresh_mail_continues_dispatching() {
        let (accounts, token) = queued();
        accounts.stack.sql("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,completed_at) SELECT 1,1,'one@example.test',ARRAY['remote@provider.test'],'expired',now()-interval '8 days' FROM generate_series(1,25); INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,completed_at) VALUES(2,1,'other@example.test',ARRAY['remote@provider.test'],'foreign',now()-interval '8 days')");
        let relay = Relay::given(RelayMode::Accept);
        accounts.stack.outbound_once(&token, &relay.address);
        assert_eq!(relay.delivered.lock().unwrap().len(), 1);
        let remaining=accounts.stack.sql("SELECT count(*) FROM justobox.outbound_queue WHERE tenant_id=1 AND completed_at<now()-interval '7 days'").trim().parse::<usize>().unwrap();
        assert!(
            remaining > 0 && remaining < 25,
            "cleanup must make bounded progress"
        );
        for _ in 0..3 {
            accounts.stack.outbound_once(&token, &relay.address);
        }
        assert_eq!(accounts.stack.sql("SELECT count(*) FROM justobox.outbound_queue WHERE tenant_id=1 AND completed_at<now()-interval '7 days'").trim(),"0");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT count(*) FROM justobox.outbound_queue WHERE tenant_id=2")
                .trim(),
            "1"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn token_expiry_during_an_authorized_attempt_does_not_discard_known_relay_acceptance() {
        let (accounts, token) = queued();
        let results = accounts.stack.sql(&finish_after_expiry(&token));
        assert_eq!(
            results
                .lines()
                .filter(|line| matches!(*line, "t" | "42501"))
                .collect::<Vec<_>>(),
            ["t", "42501", "42501"]
        );
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status FROM justobox.outbound_deliveries")
                .trim(),
            "delivered"
        );
        assert!(!accounts.stack.outbound_result(&token, "127.0.0.1:1", &[]));
    }

    fn finish_after_expiry(token: &str) -> String {
        [
            "BEGIN; SET ROLE justobox_runtime;\n".into(),
            bind_text("SELECT justobox.outbound_authorize($1,'one@example.test')", &[token]),
            "INSERT INTO justobox.outbound_deliveries(queue_id,tenant_id,account_id,recipient) VALUES (1,1,1,'remote@provider.test');
            SAVEPOINT invalid_retry;
            \\set ON_ERROR_STOP off
            UPDATE justobox.outbound_deliveries SET next_attempt_at='infinity' WHERE queue_id=1;
            \\echo :SQLSTATE
            ROLLBACK TO invalid_retry;
            UPDATE justobox.outbound_deliveries SET next_attempt_at=now() WHERE queue_id=1;
            \\echo :SQLSTATE
            ROLLBACK TO invalid_retry;
            \\set ON_ERROR_STOP on
            RESET ROLE;\n".into(),
            bind_text("UPDATE justobox.access_tokens SET expires_at=now()-interval '1 second' WHERE token_hash=sha256(convert_to($1,'UTF8'))", &[token]),
            "SET ROLE justobox_runtime;
            UPDATE justobox.outbound_deliveries SET status='delivered',attempts=1,last_code=250 WHERE queue_id=1;
            UPDATE justobox.outbound_queue SET completed_at=now() WHERE id=1;
            COMMIT;\n".into(),
        ]
        .concat()
    }
}
mod safety {
    use super::*;

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn external_dispatch_can_start_after_ten_seconds() {
        let (accounts, token) = queued();
        accounts
            .stack
            .sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '11 seconds'");
        accounts.stack.outbound_once(&token, "127.0.0.1:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT attempts FROM justobox.outbound_deliveries")
                .trim(),
            "1"
        );
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn new_mail_waits_ten_seconds_and_can_be_cancelled_before_external_dispatch() {
        let (accounts, token) = queued();
        accounts
            .stack
            .sql("UPDATE justobox.outbound_queue SET created_at=now()");
        accounts.stack.outbound_once(&token, "127.0.0.1:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT attempts FROM justobox.outbound_deliveries")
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
            .sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '1 minute'");
        accounts.stack.outbound_once(&token, "127.0.0.1:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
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
                "JUSTOBOX_RELAY_USERNAME=test-user",
                "JUSTOBOX_RELAY_PASSWORD_FILE=/run/secrets/runtime"
            ]
        ));
        assert_eq!(relay.delivered.lock().unwrap().len(), 1);
    }

    #[test]
    #[ignore = "owns an isolated Compose project"]
    fn bare_newlines_in_stored_headers_are_rejected_before_contacting_the_relay() {
        let (accounts, token) = queued();
        accounts.stack.sql("UPDATE justobox.outbound_queue SET raw_message=convert_to(E'From: one@example.test\\r\\nSubject: harmless\\nBcc: hidden@provider.test\\r\\n\\r\\nbody\\r\\n','UTF8')");
        accounts.stack.outbound_once(&token, "127.0.0.1:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status,last_code FROM justobox.outbound_deliveries")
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
        accounts.stack.outbound_once(&token, "127.0.0.1:1");
        accounts
            .stack
            .sql("UPDATE justobox.outbound_deliveries SET attempts=32,next_attempt_at=now()");
        accounts.stack.outbound_once(&token, "127.0.0.1:1");
        assert_eq!(
            accounts
                .stack
                .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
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
            .sql("DELETE FROM justobox.schema_version WHERE version=7");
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
    accounts.stack.sql("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE application_name='justobox-outbound'");
    assert!(!worker.wait().unwrap().success());
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_deliveries")
            .trim(),
        "0"
    );
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(relay.delivered.lock().unwrap().len(), 2);
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status FROM justobox.outbound_deliveries")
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
            .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
            .trim(),
        "delivered|1"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn terminal_mail_releases_submission_capacity_and_old_evidence_is_cleaned_up() {
    let mut accounts = Accounts::given();
    let token = accounts.token(1, 1);
    accounts.stack.sql("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,completed_at) SELECT 1,1,'one@example.test',ARRAY['remote@provider.test'],'old',now() FROM generate_series(1,100); INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,completed_at) VALUES(1,1,'one@example.test',ARRAY['remote@provider.test'],'expired',now()-interval '8 days')");
    accounts.stack.enable_submission();
    let mut client = super::submission::authenticated(&accounts, &token);
    super::submission::envelope(&mut client);
    let bytes = "From: one@example.test\r\nSubject: submitted\r\n\r\nbody\r\n";
    assert!(client.command(&format!("{bytes}.")).starts_with("250"));
    accounts.stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '1 minute' WHERE completed_at IS NULL");
    let relay = Relay::given(RelayMode::Accept);
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(
        relay.delivered.lock().unwrap().as_slice(),
        &[bytes.as_bytes().to_vec()]
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "101"
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.messages WHERE tenant_id=1 AND account_id=2")
            .trim(),
        "1"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn successful_relay_delivery_preserves_dot_lines_and_is_not_sent_again() {
    let (accounts, token) = queued();
    accounts.stack.sql("UPDATE justobox.outbound_queue SET raw_message=convert_to(E'From: one@example.test\\r\\nSubject: outbound\\r\\n\\r\\n.hello\\r\\n..world\\r\\n','UTF8')");
    let relay = Relay::given(RelayMode::Accept);
    accounts.stack.outbound_once(&token, &relay.address);
    accounts.stack.outbound_once(&token, &relay.address);
    assert!(!accounts.stack.cancel_outbound(&token, "1"));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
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
            .sql("SELECT completed_at IS NOT NULL FROM justobox.outbound_queue")
            .trim(),
        "t"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn recipients_retry_independently_without_resending_successes_or_permanent_failures() {
    let (accounts, token) = queued();
    accounts.stack.sql("UPDATE justobox.outbound_queue SET recipients=ARRAY['good@provider.test','temp@provider.test','bad@provider.test']");
    let relay = Relay::given(RelayMode::ByRecipient);
    for _ in 0..3 {
        accounts.stack.outbound_once(&token, &relay.address);
    }
    assert_eq!(accounts.stack.sql("SELECT recipient,status,attempts,last_code FROM justobox.outbound_deliveries ORDER BY recipient").trim(),"bad@provider.test|failed|1|550\ngood@provider.test|delivered|1|250\ntemp@provider.test|pending|1|450");
    assert_eq!(relay.delivered.lock().unwrap().len(), 1);
    drop(relay);
    accounts.stack.sql(
        "UPDATE justobox.outbound_deliveries SET next_attempt_at=now() WHERE status='pending'",
    );
    let relay = Relay::given(RelayMode::Accept);
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(relay.delivered.lock().unwrap().len(), 1);
    assert_eq!(accounts.stack.sql("SELECT status,attempts FROM justobox.outbound_deliveries WHERE recipient='temp@provider.test'").trim(),"delivered|2");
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
            .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
            .trim(),
        "pending|1"
    );
    accounts
        .stack
        .sql("UPDATE justobox.outbound_deliveries SET next_attempt_at=now()");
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
            .sql("SELECT status,last_code FROM justobox.outbound_deliveries")
            .trim(),
        "pending|"
    );
    drop(relay);
    accounts
        .stack
        .sql("UPDATE justobox.outbound_deliveries SET next_attempt_at=now()");
    let relay = Relay::given(RelayMode::RejectData);
    accounts.stack.outbound_once(&token, &relay.address);
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,last_code FROM justobox.outbound_deliveries")
            .trim(),
        "failed|554"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn expired_mail_and_unknown_hosted_recipients_fail_without_contacting_a_relay() {
    let (accounts, token) = queued();
    accounts.stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '49 hours'; INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,created_at) SELECT tenant_id,account_id,sender,ARRAY['unknown@example.test'],raw_message,now()-interval '1 minute' FROM justobox.outbound_queue");
    for _ in 0..2 {
        accounts.stack.outbound_once(&token, "127.0.0.1:1");
    }
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,last_code FROM justobox.outbound_deliveries ORDER BY queue_id")
            .trim(),
        "failed|550\nfailed|550"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn forged_from_duplicate_from_and_bcc_headers_never_leave_the_queue() {
    let (accounts, token) = queued();
    accounts.stack.sql("DELETE FROM justobox.outbound_queue");
    for headers in [
        "From: other@example.test",
        "From: one@example.test\\r\\nFrom: other@example.test",
        "From: one@example.test\\r\\nBcc: secret@provider.test",
    ] {
        accounts.stack.sql(&format!("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) VALUES(1,1,'one@example.test',ARRAY['remote@provider.test'],convert_to(E'{headers}\\r\\n\\r\\nbody\\r\\n','UTF8'))"));
        accounts.stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '1 minute' WHERE completed_at IS NULL");
        accounts.stack.outbound_once(&token, "127.0.0.1:1");
    }
    assert_eq!(accounts.stack.sql("SELECT count(*) FROM justobox.outbound_deliveries WHERE status='failed' AND last_code=550").trim(),"3");
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn revoked_expired_foreign_and_suspended_tokens_cannot_dispatch_queued_mail() {
    let (accounts, token) = queued();
    let foreign = accounts.token(2, 1);
    assert!(!accounts.stack.outbound_result(&foreign, "127.0.0.1:1", &[]));
    accounts.change_token(&token, "revoked=true");
    assert!(!accounts.stack.outbound_result(&token, "127.0.0.1:1", &[]));
    accounts.change_token(&token, "revoked=false,expires_at=now()-interval '1 second'");
    assert!(!accounts.stack.outbound_result(&token, "127.0.0.1:1", &[]));
    accounts.change_token(&token, "expires_at=now()+interval '1 hour'");
    accounts.active(1, 1, false);
    assert!(!accounts.stack.outbound_result(&token, "127.0.0.1:1", &[]));
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_deliveries")
            .trim(),
        "0"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn dispatch_cannot_read_or_change_other_accounts_and_tenants() {
    let (accounts, token) = queued();
    accounts.stack.sql("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) SELECT 1,2,'two@example.test',recipients,raw_message FROM justobox.outbound_queue; INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) SELECT 2,1,'other@example.test',recipients,raw_message FROM justobox.outbound_queue LIMIT 1");
    accounts.stack.outbound_once(&token, "127.0.0.1:1");
    assert_eq!(
        accounts
            .stack
            .sql("SELECT tenant_id,account_id FROM justobox.outbound_deliveries")
            .trim(),
        "1|1"
    );
    assert_eq!(accounts.stack.sql("SET ROLE justobox_runtime; SET justobox.tenant_id='2'; SET justobox.account_id='1'; SELECT count(*) FROM justobox.outbound_deliveries").lines().last().unwrap(),"0");
    accounts.stack.sql(
        "UPDATE justobox.outbound_queue SET completed_at=now()-interval '8 days' WHERE tenant_id=2",
    );
    let writes = accounts.stack.sql("SET ROLE justobox_runtime;
        SET justobox.tenant_id='1'; SET justobox.account_id='1';
        WITH changed AS (UPDATE justobox.outbound_deliveries SET status='failed' RETURNING queue_id)
        SELECT count(*) FROM changed;
        SET justobox.tenant_id='2'; SET justobox.account_id='1';
        WITH removed AS (DELETE FROM justobox.outbound_queue RETURNING id)
        SELECT count(*) FROM removed;
        SELECT has_table_privilege('justobox_runtime','justobox.outbound_write_grants','SELECT,INSERT,UPDATE,DELETE')");
    assert_eq!(
        writes
            .lines()
            .filter(|v| matches!(*v, "0" | "f"))
            .collect::<Vec<_>>(),
        ["0", "0", "f"]
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn relay_certificate_hostname_mismatch_keeps_mail_pending() {
    let (accounts, token) = queued();
    let relay = Relay::given(RelayMode::Accept);
    assert!(accounts.stack.outbound_result(
        &token,
        &relay.address,
        &["JUSTOBOX_RELAY_NAME=wrong.example.test"]
    ));
    assert!(relay.delivered.lock().unwrap().is_empty());
    assert_eq!(
        accounts
            .stack
            .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
            .trim(),
        "pending|1"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn unavailable_relay_preserves_mail_and_schedules_a_durable_retry() {
    let (accounts, token) = queued();
    accounts.stack.outbound_once(&token, "127.0.0.1:1");
    let state = accounts
        .stack
        .sql("SELECT status,attempts,next_attempt_at>now() FROM justobox.outbound_deliveries");
    assert_eq!(state.trim(), "pending|1|t");
    accounts.stack.restart("app");
    accounts.stack.outbound_once(&token, "127.0.0.1:1");
    assert_eq!(
        accounts
            .stack
            .sql("SELECT attempts FROM justobox.outbound_deliveries")
            .trim(),
        "1"
    );
    assert_eq!(
        accounts
            .stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "1"
    );
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn compose_readiness_shows_only_the_signed_in_accounts_durable_queue_status() {
    use crate::fixture::Browser;

    let browser = Browser::given();
    let stack = &browser.accounts.stack;
    stack.sql("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,created_at)
        VALUES(1,1,'one@example.test',ARRAY['remote@provider.test'],
               convert_to(E'From: one@example.test\\r\\n\\r\\nhello\\r\\n','UTF8'),now()-interval '2 minutes')");
    let path = "/compose/readiness";
    let owner = browser.cookie("one@example.test");
    let other = browser.cookie("two@example.test");
    let foreign = browser.cookie("other@example.test");
    let queue = |cookie: &str| browser.request(path, Some(cookie), None).json()["queue"].clone();

    let unauthenticated = browser.request(path, None, None);
    let before_poll = queue(&owner);

    assert_eq!(unauthenticated.status, 401);
    assert_eq!(before_poll["workerRecentlyActive"], false);

    stack.outbound_once(&browser.accounts.token(1, 1), "127.0.0.1:1");
    stack.replace("app");
    let (owner_queue, other_queue, foreign_queue) = (queue(&owner), queue(&other), queue(&foreign));

    assert_retrying_queue(&owner_queue);
    assert_inactive_queue(&other_queue, 0);
    assert_inactive_queue(&foreign_queue, 0);

    stack.sql("UPDATE justobox.outbound_worker_activity SET polled_at=now()-interval '3 minutes'");
    let stale_queue = queue(&owner);

    assert_inactive_queue(&stale_queue, 1);
}

fn assert_retrying_queue(status: &serde_json::Value) {
    assert_eq!(status["pendingMessages"], 1);
    assert!(status["pendingBytes"].as_i64().unwrap() > 0);
    assert!(status["oldestPendingSeconds"].as_i64().unwrap() >= 120);
    assert_eq!(status["retryingRecipients"], 1);
    assert_eq!(status["workerRecentlyActive"], true);
}

fn assert_inactive_queue(status: &serde_json::Value, messages: i64) {
    assert_eq!(status["pendingMessages"], messages);
    assert_eq!(status["workerRecentlyActive"], false);
}

#[test]
#[ignore = "owns an isolated Compose project"]
fn shared_worker_can_scope_each_queued_sender_without_mailbox_access() {
    let accounts = Accounts::given();
    let stack = &accounts.stack;
    stack.sql(
        "INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message,created_at)
         SELECT tenant_id,account_id,address,ARRAY['remote@provider.test'],convert_to('fixture','UTF8'),
                now()-interval '1 minute'
         FROM justobox.accounts WHERE address IN ('one@example.test','other@example.test')
         ORDER BY tenant_id",
    );

    let first = stack.sql(
        "\\set QUIET 1\nBEGIN; SET LOCAL ROLE justobox_outbound_worker;
         SET LOCAL justobox.tenant_id='2'; SET LOCAL justobox.account_id='1';
         SELECT count(*) FROM justobox.outbound_queue;
         SELECT justobox.outbound_worker_scope('example.test',60);
         SELECT sender FROM justobox.outbound_queue;
         ROLLBACK;",
    );
    stack.sql(
        "UPDATE justobox.outbound_queue SET completed_at=now() WHERE sender='one@example.test'",
    );
    let second = stack.sql(
        "\\set QUIET 1\nBEGIN; SET LOCAL ROLE justobox_outbound_worker;
         SELECT justobox.outbound_worker_scope('example.test',60);
         SELECT sender FROM justobox.outbound_queue;
         ROLLBACK;",
    );

    assert_eq!(first.trim(), "0\none@example.test\none@example.test");
    assert_eq!(second.trim(), "other@example.test\nother@example.test");
    assert_eq!(
        stack.sql("SELECT NOT (
            has_table_privilege('justobox_outbound_worker','justobox.accounts','SELECT')
            OR has_table_privilege('justobox_outbound_worker','justobox.messages','SELECT')
            OR has_table_privilege('justobox_outbound_worker','justobox.access_tokens','SELECT')
            OR has_function_privilege('justobox_runtime','justobox.outbound_worker_scope(text,integer)','EXECUTE')
        )").trim(),
        "t"
    );
}
