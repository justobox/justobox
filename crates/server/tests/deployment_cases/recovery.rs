use crate::fixture::{lose_acknowledgement, wire, Accounts, SmtpMailbox, Stack};

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_migrations_are_repeated_runtime_can_still_read_schema_version() {
    let stack = Stack::start();
    stack.compose(&["run", "--rm", "--no-deps", "migrate"]);
    stack.wait_ready(200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_loading_device_history_the_database_exposes_rows_without_credential_access() {
    let stack = Stack::start();

    let boundaries = stack.sql(
        "SELECT to_regprocedure('justobox.list_sessions(text)') IS NULL,
                to_regprocedure('justobox.list_auth_events(text)') IS NULL,
                has_table_privilege('justobox_runtime', 'justobox.browser_sessions', 'SELECT'),
                has_table_privilege('justobox_runtime', 'justobox.auth_events', 'SELECT')",
    );

    assert_eq!(boundaries.trim(), "t|t|f|f");
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_creating_the_outbound_delivery_table_fixed_width_fields_come_first() {
    let stack = Stack::start();

    let columns = stack.sql(
        "SELECT string_agg(attname::text, ', ' ORDER BY attnum)
         FROM pg_attribute
         WHERE attrelid = 'justobox.outbound_deliveries'::regclass
           AND attnum > 0 AND NOT attisdropped",
    );

    assert_eq!(
        columns.trim(),
        "queue_id, tenant_id, account_id, next_attempt_at, attempts, last_code, recipient, status"
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_authentication_migration_is_missing_readiness_is_unavailable() {
    let stack = Stack::start();
    stack.sql("DELETE FROM justobox.schema_version WHERE version=3");
    assert_eq!(wire(&stack, b"GET /ready HTTP/1.1\r\n\r\n").status, 503);
    stack.compose(&["run", "--rm", "--no-deps", "migrate"]);
    stack.wait_ready(200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_browser_session_migration_is_missing_readiness_is_unavailable() {
    let stack = Stack::start();
    stack.sql("DELETE FROM justobox.schema_version WHERE version=4");
    assert_eq!(wire(&stack, b"GET /ready HTTP/1.1\r\n\r\n").status, 503);
    stack.compose(&["run", "--rm", "--no-deps", "migrate"]);
    stack.wait_ready(200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_using_application_roles_administrator_privileges_are_unavailable() {
    let stack = Stack::start();
    let roles=stack.sql("SELECT rolname,rolsuper,rolcreatedb,rolcreaterole FROM pg_roles WHERE rolname IN ('justobox_migrator','justobox_runtime')");
    assert!(roles.contains("justobox_migrator|f|f|f"));
    assert!(roles.contains("justobox_runtime|f|f|f"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_using_runtime_role_schema_can_be_read_but_not_changed() {
    let stack = Stack::start();
    let privileges=stack.sql("SELECT has_table_privilege('justobox_runtime','justobox.schema_version','SELECT'),has_table_privilege('justobox_runtime','justobox.schema_version','INSERT'),has_schema_privilege('justobox_runtime','justobox','CREATE'),has_database_privilege('justobox_runtime','justobox','CREATE'),has_database_privilege('justobox_runtime','justobox','TEMP')");
    assert_eq!(privileges.trim(), "t|f|f|f|f");
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_stops_readiness_fails_and_recovers_after_restart() {
    let stack = Stack::start();
    stack.compose(&["stop", "db"]);
    stack.wait_ready(503);
    stack.compose(&["start", "db"]);
    stack.wait_ready(200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_containers_are_replaced_committed_data_remains_readable() {
    let stack = Stack::start();
    stack.sql("CREATE TABLE justobox.persistence_probe(value text); INSERT INTO justobox.persistence_probe VALUES ('survived')");
    stack.replace("db");
    stack.replace("app");
    assert_eq!(
        stack
            .sql("SELECT value FROM justobox.persistence_probe")
            .trim(),
        "survived"
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_runtime_has_no_mailbox_context_no_content_is_visible() {
    let accounts = Accounts::given_mail();
    let result = accounts
        .stack
        .sql("SET ROLE justobox_runtime; SELECT count(*) FROM justobox.messages");
    assert_eq!(result.lines().last(), Some("0"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_runtime_queries_without_account_filters_row_security_still_scopes_mail() {
    let accounts = Accounts::given_mail();
    let result=accounts.stack.sql("BEGIN; SET LOCAL ROLE justobox_runtime; SELECT set_config('justobox.tenant_id','1',true),set_config('justobox.account_id','1',true); SELECT count(*),bool_and(tenant_id=1 AND account_id=1) FROM justobox.messages; COMMIT");
    assert!(result.contains("105|t"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_runtime_attempts_account_provisioning_or_message_edits_privileges_deny_it() {
    let stack = Stack::start();
    let result=stack.sql("SELECT has_table_privilege('justobox_runtime','justobox.accounts','INSERT'),has_table_privilege('justobox_runtime','justobox.messages','UPDATE'),has_table_privilege('justobox_runtime','justobox.messages','DELETE')");
    assert_eq!(result.trim(), "f|f|f");
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_committed_mail_survives_container_replacement_bytes_remain_exact() {
    let stack = populated_storage();
    let original = first_message(&stack);
    assert!(!original.trim().is_empty());
    stack.replace("db");
    assert_eq!(first_message(&stack), original);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_backup_is_restored_on_an_empty_instance_mail_remains_exact() {
    let stack = populated_storage();
    let empty = Stack::start();
    empty.restore(&stack.backup());
    assert_eq!(first_message(&empty), first_message(&stack));
    assert_eq!(
        stack.sql("SELECT count(*) FROM justobox.messages"),
        empty.sql("SELECT count(*) FROM justobox.messages")
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_the_process_crashes_before_commit_no_mail_is_acknowledged_or_retained() {
    let mailbox = SmtpMailbox::given();
    mailbox.stack.sql("CREATE FUNCTION justobox.test_delay() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_sleep(30); RETURN NEW; END $$; CREATE TRIGGER test_delay BEFORE INSERT ON justobox.messages FOR EACH ROW EXECUTE FUNCTION justobox.test_delay()");
    let mut connection = mailbox.conversation();
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    connection.begin_data();
    connection.finish_data(&mailbox.message);
    mailbox.wait_for_pending_insert();
    mailbox.stack.compose(&["stop", "--timeout", "0", "smtp"]);
    assert!(!connection.reply().starts_with(b"250"));
    assert_eq!(mailbox.copies(3, 1), 0);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_acknowledged_mail_is_followed_by_a_crash_it_remains_readable() {
    let mailbox = SmtpMailbox::given();
    mailbox.delivered();
    mailbox
        .stack
        .compose(&["stop", "--timeout", "0", "smtp", "db"]);
    mailbox.stack.compose(&["start", "db"]);
    mailbox.stack.wait_ready(200);
    assert_eq!(mailbox.copies(3, 1), 1);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_is_down_smtp_acceptance_fails_temporarily_and_recovers() {
    let mailbox = SmtpMailbox::given();
    mailbox.stack.compose(&["stop", "db"]);
    assert!(mailbox
        .conversation()
        .envelope(b"smtp@example.test")
        .starts_with(b"451"));
    mailbox.stack.compose(&["start", "db"]);
    mailbox.stack.wait_ready(200);
    mailbox.delivered();
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_stops_during_data_acceptance_is_temporary() {
    let mailbox = SmtpMailbox::given();
    let mut connection = mailbox.conversation();
    assert!(connection
        .envelope(b"smtp@example.test")
        .starts_with(b"250"));
    connection.begin_data();
    mailbox.stack.compose(&["stop", "db"]);
    connection.finish_data(&mailbox.message);
    assert!(connection.reply().starts_with(b"451"));
    mailbox.stack.compose(&["start", "db"]);
    mailbox.stack.wait_ready(200);
    assert_eq!(mailbox.copies(3, 1), 0);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_committed_reply_is_lost_retry_can_create_a_duplicate() {
    let mailbox = SmtpMailbox::given();
    lose_acknowledgement(&mailbox.stack, &mailbox.message);
    mailbox.stack.compose(&["stop", "--timeout", "0", "smtp"]);
    mailbox.stack.restart("smtp");
    mailbox.delivered();
    assert_eq!(mailbox.copies(3, 1), 2);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_backup_is_restored_acknowledged_smtp_mail_and_its_attachment_are_readable() {
    let mailbox = SmtpMailbox::given();
    mailbox.delivered();
    let empty = Stack::start();
    empty.restore(&mailbox.stack.backup());
    let recovered = SmtpMailbox {
        stack: empty,
        message: mailbox.message.clone(),
    };
    assert_eq!(recovered.copies(3, 1), 1);
    assert_eq!(recovered.copies(4, 1), 0);
}

fn populated_storage() -> Stack {
    let accounts = Accounts::given();
    accounts.store_message(include_bytes!("../mailbox_support/message.eml"));
    accounts.stack
}

fn first_message(stack: &Stack) -> String {
    stack.sql("SET ROLE justobox_runtime; SET justobox.tenant_id='1'; SET justobox.account_id='1'; SELECT id,tenant_id,account_id,encode(raw_message,'hex') FROM justobox.messages WHERE tenant_id=1 AND account_id=1")
        .lines().filter(|line| line.contains('|')).collect::<Vec<_>>().join("\n")
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_initialization_is_slow_startup_waits_before_running_migrations() {
    let stack = Stack::start_with_delay(8);
    stack.wait_ready(200);
}
