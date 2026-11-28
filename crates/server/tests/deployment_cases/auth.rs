use crate::fixture::Accounts;
use serde_json::json;

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_credentials_are_valid_identity_comes_only_from_their_account() {
    let accounts = Accounts::given();
    for (tenant, account) in [(1, 1), (1, 2), (2, 1)] {
        let token = accounts.token(tenant, account);
        assert_eq!(
            accounts.identity(Some(&token)).json(),
            json!({"tenantId":tenant.to_string(),"accountId":account.to_string()})
        );
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_credentials_are_missing_unknown_expired_or_revoked_access_is_denied() {
    let accounts = Accounts::given();
    let expired = accounts.token(1, 1);
    let revoked = accounts.token(1, 1);
    accounts.change_token(&expired, "expires_at=now()-interval '1 second'");
    accounts.change_token(&revoked, "revoked=true");
    for token in [
        None,
        Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        Some(expired.as_str()),
        Some(revoked.as_str()),
    ] {
        let response = accounts.identity(token);
        assert_eq!(response.status, 401);
        assert_eq!(response.body, "unauthorized\n");
        assert!(response.headers.contains("WWW-Authenticate: Bearer"));
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_access_is_suspended_or_revoked_the_next_request_is_denied() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    accounts.identity(Some(&token)).json();
    accounts.active(1, 1, false);
    assert_eq!(accounts.identity(Some(&token)).status, 401);
    accounts.active(1, 1, true);
    accounts.change_token(&token, "revoked=true");
    assert_eq!(accounts.identity(Some(&token)).status, 401);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_caller_supplies_another_account_identity_the_credential_scope_wins() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    let request=format!("GET /account HTTP/1.1\r\nAuthorization: Bearer {token}\r\nX-Tenant-Id: 2\r\nX-Account-Id: 2\r\n\r\n");
    let response = super::fixture::wire(&accounts.stack, request.as_bytes());
    assert_eq!(response.json(), json!({"tenantId":"1","accountId":"1"}));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_the_app_restarts_credentials_remain_valid() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    accounts.stack.replace("app");
    accounts.identity(Some(&token)).json();
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_runtime_attempts_to_read_or_manage_credentials_privileges_deny_it() {
    let accounts = Accounts::given();
    let result=accounts.stack.sql("SELECT has_table_privilege('justobox_runtime','justobox.access_tokens','SELECT'),has_table_privilege('justobox_runtime','justobox.access_tokens','INSERT'),has_table_privilege('justobox_runtime','justobox.access_tokens','UPDATE'),has_table_privilege('justobox_runtime','justobox.access_tokens','DELETE'),EXISTS (SELECT 1 FROM pg_proc p, aclexplode(p.proacl) acl WHERE p.oid='justobox.authenticate(text)'::regprocedure AND acl.grantee=0 AND acl.privilege_type='EXECUTE')");
    assert_eq!(result.trim(), "f|f|f|f|f");
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_is_unavailable_identity_fails_closed_and_recovers() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    accounts.stack.compose(&["stop", "db"]);
    let response = accounts.identity(Some(&token));
    assert_eq!(response.status, 503);
    assert_eq!(response.body, "unavailable\n");
    accounts.stack.compose(&["start", "db"]);
    accounts.stack.wait_ready(200);
    accounts.identity(Some(&token)).json();
}
