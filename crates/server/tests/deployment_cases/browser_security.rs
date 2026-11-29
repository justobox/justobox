use crate::fixture::{password, random_password, Browser, Stack};
use serde_json::json;

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_an_identity_is_rebound_its_previous_accounts_authentication_history_stays_private() {
    let browser = Browser::given();
    browser.cookie("one@example.test");
    let other = browser.cookie("other@example.test");
    browser.accounts.stack.sql("UPDATE justobox.auth_identities SET tenant_id=2,account_id=1 WHERE subject='one@example.test'");
    let events = browser.request("/auth/events", Some(&other), None).json();
    assert_eq!(events["events"].as_array().unwrap().len(), 1);
}

#[test]
#[ignore = "owns isolated disposable Compose projects"]
fn when_delivered_mail_is_crashed_and_restored_new_sessions_can_read_its_body_and_attachment() {
    let browser = Browser::given();
    let id = browser.deliver();
    let cookie = browser.cookie("one@example.test");
    browser
        .accounts
        .stack
        .compose(&["stop", "--timeout", "0", "smtp", "db"]);
    browser.accounts.stack.compose(&["start", "db"]);
    browser.accounts.stack.wait_ready(200);
    let path = format!("/messages/{id}/body");
    let before = browser.request(&path, Some(&cookie), None).json();
    let download = before["attachments"][0]["downloadUrl"].as_str().unwrap();
    assert_eq!(
        browser.download(download, &cookie).2,
        [0, 255, 128, 65, 66, 67]
    );
    let empty = Stack::start();
    empty.restore(&browser.accounts.stack.backup());
    assert_eq!(
        empty
            .sql("SELECT count(*) FROM justobox.browser_sessions")
            .trim(),
        "0"
    );
    let restored = Browser::restored(empty);
    assert_eq!(restored.request(&path, Some(&cookie), None).status, 401);
    let fresh = restored.cookie("one@example.test");
    assert_eq!(restored.request(&path, Some(&fresh), None).json(), before);
    assert_eq!(
        restored.download(download, &fresh).2,
        [0, 255, 128, 65, 66, 67]
    );
    for username in ["two@example.test", "other@example.test"] {
        let foreign = restored.cookie(username);
        assert_eq!(restored.request(&path, Some(&foreign), None).status, 404);
        assert_eq!(restored.download(download, &foreign).0, 404);
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_origin_is_missing_or_foreign_cookie_posts_cannot_read_or_revoke_sessions() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    for origin in [None, Some("null"), Some("http://foreign.test")] {
        for path in ["/jmap", "/session/logout", "/sessions/revoke"] {
            assert_eq!(
                browser
                    .request_from(path, Some(&cookie), Some(json!({})), origin)
                    .status,
                403
            );
        }
    }
    assert_eq!(browser.request("/account", Some(&cookie), None).status, 200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_activity_continues_idle_expiry_moves_but_absolute_expiry_and_identity_changes_stop_access()
{
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    browser
        .accounts
        .stack
        .sql("UPDATE justobox.browser_sessions SET last_seen=now()-interval '29 days'");
    assert_eq!(browser.request("/account", Some(&cookie), None).status, 200);
    assert_eq!(
        browser
            .accounts
            .stack
            .sql("SELECT last_seen>now()-interval '1 minute' FROM justobox.browser_sessions")
            .trim(),
        "t"
    );
    browser
        .accounts
        .stack
        .sql("UPDATE justobox.browser_sessions SET expires_at=now()-interval '1 second'");
    assert_eq!(browser.request("/account", Some(&cookie), None).status, 401);
    let disabled = browser.cookie("one@example.test");
    browser.accounts.stack.sql("UPDATE justobox.auth_identities SET enabled=false; UPDATE justobox.auth_identities SET enabled=true");
    assert_eq!(
        browser.request("/account", Some(&disabled), None).status,
        401
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_concurrent_logins_compete_only_eight_sessions_are_issued() {
    let browser = Browser::given();
    let successes = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..10)
            .map(|_| scope.spawn(|| browser.login("one@example.test", password()).status))
            .collect();
        jobs.into_iter()
            .map(|job| job.join().unwrap())
            .filter(|status| *status == 200)
            .count()
    });
    assert_eq!(successes, 8);
    assert_eq!(
        browser
            .accounts
            .stack
            .sql("SELECT count(*) FROM justobox.browser_sessions WHERE NOT revoked")
            .trim(),
        "8"
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_authentication_history_is_read_it_contains_scoped_failures_and_no_reusable_secrets() {
    let browser = Browser::given();
    assert_eq!(
        browser
            .login("one@example.test", &random_password())
            .status,
        401
    );
    let cookie = browser.cookie("one@example.test");
    let events = browser.request("/auth/events", Some(&cookie), None).json();
    assert!(events["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["event"] == "login_failure"));
    assert!(events["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|e| e["method"] == "password"));
    assert!(!events.to_string().contains(password()));
    let privileges = browser.accounts.stack.sql("SELECT bool_and(NOT has_table_privilege('justobox_runtime','justobox.'||t,p)) FROM unnest(ARRAY['auth_identities','password_credentials','browser_sessions','auth_events','login_budget']) t CROSS JOIN unnest(ARRAY['SELECT','INSERT','UPDATE','DELETE']) p");
    assert_eq!(privileges.trim(), "t");
    let public_grants = browser.accounts.stack.sql("SELECT count(*) FROM pg_proc f JOIN pg_namespace n ON n.oid=f.pronamespace CROSS JOIN LATERAL aclexplode(f.proacl) a WHERE n.nspname='justobox' AND f.prosecdef AND a.grantee=0 AND a.privilege_type='EXECUTE'");
    assert_eq!(public_grants.trim(), "0");
}
