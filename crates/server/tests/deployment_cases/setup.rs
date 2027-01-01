use crate::fixture::{
    password, random_password, reissue_link, register_account, register_with_password, setup_token,
    wire, HttpResponse, SmtpConversation, Stack,
};
use serde_json::{json, Value};

const EMAIL: &str = "first@example.test";

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_an_address_is_too_long_setup_rejects_it_before_consuming_the_link() {
    let mut stack = Stack::start();
    stack.enable_browser();
    let token = reissue_link(&stack);
    let oversized = format!(
        "{}@{}.{}.{}",
        "a".repeat(64),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(62)
    );

    let address_constraint = stack.sql(
        "SELECT NOT EXISTS (
            SELECT 1 FROM pg_constraint WHERE conrelid = 'justobox.accounts'::regclass
            AND conname = 'accounts_address_check'
         )",
    );
    let rejected = register_account(&stack, &oversized, &token);
    let direct = direct_oversized_setup(&stack, &token);
    let accepted = register_account(&stack, EMAIL, &token);

    assert_eq!(address_constraint.trim(), "t");
    assert_eq!(rejected.status, 400);
    assert!(direct.lines().any(|line| line == "44000"));
    assert_eq!(accepted.status, 200);
}

fn direct_oversized_setup(stack: &Stack, token: &str) -> String {
    stack.sql(&format!(
        "\\set ON_ERROR_STOP off
         BEGIN;
         SET LOCAL ROLE justobox_runtime;
         SET LOCAL justobox.setup_token = '{token}';
         INSERT INTO justobox.setup_claim (claimed_by, singleton)
         VALUES (pg_current_xact_id(), true);
         INSERT INTO justobox.setup_account (tenant_id, account_id, address, is_instance_admin)
         VALUES (1, 1, repeat('a', 255), true);
         \\echo :SQLSTATE
         ROLLBACK;"
    ))
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_an_empty_instance_is_claimed_only_one_admin_is_created_and_can_sign_in() {
    let mut stack = Stack::start();
    let startup = stack.compose(&["logs", "--no-log-prefix", "migrate"]);
    let initial = setup_token(&startup, stack.browser_origin());
    stack.enable_browser();
    let token = reissue_link(&stack);
    assert!(initial != token);
    assert_registration_requires_a_claim(&stack);
    assert_eq!(register_account(&stack, EMAIL, &"0".repeat(64)).status, 403);
    let (first, second) = std::thread::scope(|scope| {
        let request = || register_account(&stack, EMAIL, &token).status;
        let first = scope.spawn(request);
        let second = request();
        (first.join().unwrap(), second)
    });
    let mut statuses = [first, second];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 403]);
    assert_eq!(
        stack
            .sql("SELECT address FROM justobox.accounts WHERE is_instance_admin")
            .trim(),
        EMAIL
    );
    assert_eq!(
        post(
            &stack,
            "/session",
            json!({"username": EMAIL, "password": password()})
        )
        .status,
        200
    );
    stack.replace("app");
    assert!(!stack
        .compose(&["run", "--rm", "--no-deps", "migrate", "setup-link"])
        .contains("/setup#"));
    assert_eq!(register_account(&stack, EMAIL, &token).status, 403);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_setup_link_expires_the_operator_can_issue_a_new_link() {
    let mut stack = Stack::start();
    stack.enable_browser();
    let expired = reissue_link(&stack);
    stack.sql("UPDATE justobox.first_run_setup SET expires_at = now() - interval '1 minute'");
    assert_eq!(register_account(&stack, EMAIL, &expired).status, 403);
    stack.replace("app");
    let fresh = reissue_link(&stack);
    assert_eq!(register_account(&stack, EMAIL, &expired).status, 403);
    stack.sql("ALTER TABLE justobox.password_credentials ADD CONSTRAINT fixture_reject CHECK (false) NOT VALID");
    assert_eq!(register_account(&stack, EMAIL, &fresh).status, 503);
    assert_eq!(
        stack.sql("SELECT count(*) FROM justobox.accounts").trim(),
        "0"
    );
    stack.sql("ALTER TABLE justobox.password_credentials DROP CONSTRAINT fixture_reject");
    let account = register_account(&stack, EMAIL, &fresh).json();
    assert_eq!(account["username"], EMAIL);
    assert_eq!(account["outcome"], "created");
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_setup_is_closed_setup_link_names_the_administrator_and_offers_a_reset() {
    let mut stack = Stack::start();
    given_administrator(&mut stack);
    let output = stack.compose(&["run", "--rm", "--no-deps", "migrate", "setup-link"]);
    assert!(!output.contains("/setup#"));
    assert!(output.contains("First-run setup is closed"));
    assert!(output.contains(EMAIL));
    assert!(output.contains("docker compose run --rm --no-deps migrate setup-link --reset"));
    assert!(!output.contains("justobox-server setup-link --reset"));
    let native_output = stack.compose(&[
        "run",
        "--rm",
        "--no-deps",
        "-e",
        "JUSTOBOX_DEPLOYMENT=",
        "migrate",
        "setup-link",
    ]);
    assert!(native_output.contains("justobox-server setup-link --reset"));
    assert!(!native_output.contains("docker compose run"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_the_administrator_password_is_forgotten_a_reset_link_restores_access_without_data_loss() {
    let mut stack = Stack::start();
    let cookie = given_administrator_with_mail_and_session(&mut stack);
    let replacement = random_password();
    assert_reset_replaces_its_predecessor_and_redeems_once(&stack, &replacement);
    assert_new_password_replaces_old_access_and_data_survives(&stack, &cookie, &replacement);
    assert_reset_writes_require_a_claim(&stack);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_accounts_exist_without_an_administrator_identity_setup_link_and_reset_refuse() {
    let stack = Stack::start();
    stack.sql(
        "INSERT INTO justobox.accounts (tenant_id, account_id, address)
         VALUES (1, 1, 'legacy@example.test')",
    );
    let output = stack.compose(&["run", "--rm", "--no-deps", "migrate", "setup-link"]);
    assert!(output.contains("First-run setup is closed"));
    assert!(output.contains("no instance administrator with a password identity"));
    assert!(!output.contains("/setup#"));
    assert!(!output.contains("legacy@example.test"));
    let reset = stack.compose(&["run", "--rm", "--no-deps", "migrate", "setup-link", "--reset"]);
    assert!(reset.contains("nothing to reset"));
    assert!(!reset.contains("/setup#"));
}

fn given_administrator(stack: &mut Stack) {
    stack.enable_browser();
    let token = reissue_link(stack);
    assert_eq!(register_account(stack, EMAIL, &token).status, 200);
}

fn given_administrator_with_mail_and_session(stack: &mut Stack) -> String {
    given_administrator(stack);
    // Mail delivered before the reset must survive it.
    let mut conversation = SmtpConversation::connect(stack);
    assert!(conversation.envelope(EMAIL.as_bytes()).starts_with(b"250"));
    let message = include_bytes!("../deployment_support/smtp-message.eml");
    assert!(conversation.send(message).starts_with(b"250"));
    let session = post(
        stack,
        "/session",
        json!({"username": EMAIL, "password": password()}),
    );
    assert_eq!(session.status, 200);
    let cookie = session
        .headers
        .lines()
        .find_map(|line| line.strip_prefix("Set-Cookie: justobox_session="))
        .expect("sign-in issues a session cookie")
        .to_owned();
    assert_eq!(browser_state(stack, &cookie).status, 200);
    cookie
}

fn issue_reset_link(stack: &Stack) -> String {
    let output = stack.compose(&["run", "--rm", "--no-deps", "migrate", "setup-link", "--reset"]);
    assert!(output.contains(EMAIL));
    setup_token(&output, stack.browser_origin())
}

fn assert_reset_replaces_its_predecessor_and_redeems_once(stack: &Stack, replacement: &str) {
    // Issuing a reset link replaces any outstanding link.
    let stale = issue_reset_link(stack);
    let fresh = issue_reset_link(stack);
    assert_eq!(register_with_password(stack, EMAIL, &stale, replacement).status, 403);
    // A mistyped administrator address is rejected without consuming the link.
    assert_eq!(
        register_with_password(stack, "wrong@example.test", &fresh, replacement).status,
        403
    );
    let reset = register_with_password(stack, EMAIL, &fresh, replacement);
    assert_eq!(reset.status, 200);
    assert_eq!(reset.json()["outcome"], "password_reset");
    // The link is consumed by its successful use.
    assert_eq!(
        register_with_password(stack, EMAIL, &fresh, replacement).status,
        403
    );
}

fn assert_reset_writes_require_a_claim(stack: &Stack) {
    let privileges = stack.sql(
        "SELECT has_any_column_privilege('justobox_runtime', 'justobox.admin_reset_claim', 'INSERT,UPDATE'),
                has_column_privilege('justobox_runtime', 'justobox.admin_credential', 'identity_id', 'UPDATE'),
                has_table_privilege('justobox_runtime', 'justobox.admin_credential', 'SELECT'),
                has_table_privilege('justobox_runtime', 'justobox.admin_reset_grant', 'SELECT')",
    );
    assert_eq!(privileges.trim(), "f|f|f|f");
    // Without a claim bound to a live reset link, no credential row is visible.
    let unclaimed = stack.sql(
        "\\set ON_ERROR_STOP off
         BEGIN;
         SET LOCAL ROLE justobox_runtime;
         UPDATE justobox.admin_credential SET password_hash = 'rejected';
         ROLLBACK;",
    );
    assert!(unclaimed.lines().any(|line| line == "UPDATE 0"));
    // Direct claims cannot be recorded; only the gated grant view may insert.
    let direct = stack.sql(
        "\\set ON_ERROR_STOP off
         BEGIN;
         SET LOCAL ROLE justobox_runtime;
         INSERT INTO justobox.admin_reset_claim (claimed_by, token_hash)
         VALUES (pg_current_xact_id(), sha256(convert_to('unused', 'UTF8')));
         \\echo :SQLSTATE
         ROLLBACK;",
    );
    assert!(direct.lines().any(|line| line == "42501"));
    assert_eq!(
        stack
            .sql("SELECT count(*) FROM justobox.admin_reset_claim")
            .trim(),
        "1"
    );
}

fn assert_new_password_replaces_old_access_and_data_survives(
    stack: &Stack,
    cookie: &str,
    replacement: &str,
) {
    assert_eq!(
        post(
            stack,
            "/session",
            json!({"username": EMAIL, "password": password()})
        )
        .status,
        401
    );
    assert_eq!(
        post(
            stack,
            "/session",
            json!({"username": EMAIL, "password": replacement})
        )
        .status,
        200
    );
    assert_eq!(browser_state(stack, cookie).status, 401);
    assert_eq!(
        stack
            .sql("SELECT count(*) FROM justobox.messages WHERE tenant_id = 1 AND account_id = 1")
            .trim(),
        "1"
    );
    assert_eq!(stack.sql("SELECT count(*) FROM justobox.accounts").trim(), "1");
}

fn assert_registration_requires_a_claim(stack: &Stack) {
    let privileges = stack.sql(
        "SELECT bool_or(has_any_column_privilege('justobox_runtime', relation, 'INSERT,UPDATE'))
         FROM unnest(ARRAY['justobox.first_run_setup', 'justobox.accounts',
                           'justobox.auth_identities', 'justobox.password_credentials']) AS relation",
    );
    assert_eq!(privileges.trim(), "f");
    let attempt = stack.sql(
        "\\set ON_ERROR_STOP off
         BEGIN;
         SET LOCAL ROLE justobox_runtime;
         INSERT INTO justobox.setup_account (tenant_id, account_id, address, is_instance_admin)
         VALUES (1, 1, 'unclaimed@example.test', true);
         \\echo :SQLSTATE
         ROLLBACK;",
    );
    assert!(attempt.lines().any(|line| line == "44000"));
}

fn post(stack: &Stack, path: &str, body: Value) -> HttpResponse {
    let key = justobox_server::browser_auth::random_token().unwrap();
    let key = &key[..32];
    let request = format!(
        "POST {path} HTTP/1.1\r\nOrigin: {}\r\nIdempotency-Key: {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        stack.browser_origin(), body.to_string().len()
    );
    wire(stack, request.as_bytes())
}

fn browser_state(stack: &Stack, cookie: &str) -> HttpResponse {
    let request = format!("GET /sessions HTTP/1.1\r\nCookie: justobox_session={cookie}\r\n\r\n");
    wire(stack, request.as_bytes())
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn only_an_administrator_can_invite_and_the_fixed_mailbox_is_created_once() {
    let mut stack = Stack::start();
    given_administrator(&mut stack);
    let admin = invite_session(&stack, EMAIL);
    let invited = "new@dev.example.test";
    let token = issue_invite(&stack, &admin, invited);

    let preview = invite_request(&stack, "/invite/preview", None, &json!({"token": token}));
    let valid = json!({"token": token, "password": password()});
    let changed = json!({"token": token, "password": password(), "email": EMAIL});
    let tampered = invite_request(&stack, "/invite/redeem", None, &changed);
    let (created, replay) = std::thread::scope(|scope| {
        let first = scope.spawn(|| invite_request(&stack, "/invite/redeem", None, &valid));
        let second = invite_request(&stack, "/invite/redeem", None, &valid);
        let mut outcomes = [first.join().unwrap(), second];
        outcomes.sort_by_key(|response| response.status);
        let [created, replay] = outcomes;
        (created, replay)
    });

    assert_eq!(preview.json()["email"], invited);
    assert_eq!(tampered.status, 400);
    assert_eq!(created.status, 200);
    assert_eq!(created.json()["email"], invited);
    assert_eq!(replay.status, 403);
    let member = invite_session(&stack, invited);
    assert_eq!(
        invite_request(
            &stack,
            "/admin/invites",
            Some(&member),
            &json!({"email":"no@example.test"})
        )
        .status,
        403
    );
    assert_eq!(stack.sql("SELECT is_instance_admin FROM justobox.accounts WHERE address='new@dev.example.test'").trim(), "f");
}

fn issue_invite(stack: &Stack, cookie: &str, email: &str) -> String {
    let response = invite_request(
        stack,
        "/admin/invites",
        Some(cookie),
        &json!({"email": email}),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let value = response.json();
    value["inviteUrl"]
        .as_str()
        .unwrap()
        .split_once("#invite=")
        .unwrap()
        .1
        .to_owned()
}

fn invite_session(stack: &Stack, email: &str) -> String {
    let response = post(
        stack,
        "/session",
        json!({"username": email, "password": password()}),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    response
        .headers
        .lines()
        .find_map(|line| line.strip_prefix("Set-Cookie: "))
        .and_then(|value| value.split(';').next())
        .unwrap()
        .to_owned()
}

fn invite_request(stack: &Stack, path: &str, cookie: Option<&str>, body: &Value) -> HttpResponse {
    let body = body.to_string();
    let cookie = cookie.map_or(String::new(), |value| format!("Cookie: {value}\r\n"));
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost\r\nOrigin: {}\r\n{cookie}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        stack.browser_origin(), body.len()
    );
    wire(stack, request.as_bytes())
}
