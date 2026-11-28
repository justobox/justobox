use crate::fixture::{wire, HttpResponse, Stack, PASSWORD};
use serde_json::{json, Value};

const EMAIL: &str = "first@example.test";

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_an_empty_instance_is_claimed_only_one_admin_is_created_and_can_sign_in() {
    let mut stack = Stack::start();
    let startup = stack.compose(&["logs", "--no-log-prefix", "migrate"]);
    let initial = setup_token(&startup, stack.browser_origin());
    stack.enable_browser();
    let token = reissue(&stack);
    assert!(initial != token);
    assert_registration_requires_a_claim(&stack);
    assert_eq!(register(&stack, &"0".repeat(64)).status, 403);
    let (first, second) = std::thread::scope(|scope| {
        let request = || register(&stack, &token).status;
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
            json!({"username": EMAIL, "password": PASSWORD})
        )
        .status,
        200
    );
    stack.replace("app");
    assert!(!stack
        .compose(&["run", "--rm", "--no-deps", "migrate", "setup-link"])
        .contains("/setup#"));
    assert_eq!(register(&stack, &token).status, 403);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_setup_link_expires_the_operator_can_issue_a_new_link() {
    let mut stack = Stack::start();
    stack.enable_browser();
    let expired = reissue(&stack);
    stack.sql("UPDATE justobox.first_run_setup SET expires_at = now() - interval '1 minute'");
    assert_eq!(register(&stack, &expired).status, 403);
    stack.replace("app");
    let fresh = reissue(&stack);
    assert_eq!(register(&stack, &expired).status, 403);
    stack.sql("ALTER TABLE justobox.password_credentials ADD CONSTRAINT fixture_reject CHECK (false) NOT VALID");
    assert_eq!(register(&stack, &fresh).status, 503);
    assert_eq!(
        stack.sql("SELECT count(*) FROM justobox.accounts").trim(),
        "0"
    );
    stack.sql("ALTER TABLE justobox.password_credentials DROP CONSTRAINT fixture_reject");
    assert_eq!(register(&stack, &fresh).json()["username"], EMAIL);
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

fn reissue(stack: &Stack) -> String {
    let output = stack.compose(&["run", "--rm", "--no-deps", "migrate", "setup-link"]);
    setup_token(&output, stack.browser_origin())
}

fn setup_token(log: &str, origin: &str) -> String {
    let prefix = format!("{origin}/setup#");
    let token = log
        .lines()
        .find_map(|line| line.split_once(&prefix))
        .map(|(_, token)| token)
        .expect("app startup announces the setup link");
    assert_eq!(token.len(), 64);
    token.into()
}

fn register(stack: &Stack, token: &str) -> HttpResponse {
    post(
        stack,
        "/setup",
        json!({"token": token, "email": EMAIL, "password": PASSWORD}),
    )
}

fn post(stack: &Stack, path: &str, body: Value) -> HttpResponse {
    let request = format!(
        "POST {path} HTTP/1.1\r\nOrigin: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        stack.browser_origin(), body.to_string().len()
    );
    wire(stack, request.as_bytes())
}
