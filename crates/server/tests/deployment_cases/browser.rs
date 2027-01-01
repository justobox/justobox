use crate::fixture::{password, random_password, Accounts, Browser, Stack};
use serde_json::json;

#[test]
#[ignore = "owns isolated Compose resources and requires pinned Playwright Chromium"]
fn when_using_the_browser_password_login_inbox_downloads_and_device_controls_work() {
    let mut browser = Browser::given();
    crate::fixture::exercise_ui(&mut browser);
}

#[test]
#[ignore = "owns an isolated Compose project and requires pinned Playwright Chromium"]
fn mailbox_then_browser() {
    let stack = Stack::start_mailbox();
    stack.sql("INSERT INTO justobox.accounts (tenant_id,account_id,address) SELECT 1,n,'account' || n || '@example.test' FROM generate_series(1,10) n; INSERT INTO justobox.accounts (tenant_id, account_id, address, active) VALUES (1,102,'other@example.test',true),(2,202,'other-tenant@example.test',true),(2,2,'same-id@example.test',true),(2,207,'second-recipient@example.test',true),(1,11,'disabled@example.test',false)");
    stack.run_mailbox_tests();

    stack.start_browser_with_clean_database();
    let mut browser = Browser::provision(Accounts::provision(stack));
    crate::fixture::exercise_ui(&mut browser);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_user_signs_in_the_persistent_cookie_authorizes_only_their_mailbox() {
    let browser = Browser::given();
    let id = browser
        .accounts
        .store_message(b"Subject: browser\r\n\r\nhello inbox");
    let cookie = browser.cookie("one@example.test");
    assert_eq!(
        browser.request("/account", Some(&cookie), None).json(),
        json!({"tenantId":"1","accountId":"1","email":"one@example.test"})
    );
    let result = browser.jmap(&cookie, json!([["Email/query",{"accountId":"1"},"q"]]));
    assert_eq!(result["methodResponses"][0][1]["ids"], json!([id]));
    assert_eq!(
        browser
            .request(&format!("/messages/{id}/body"), Some(&cookie), None)
            .json()["text"],
        "hello inbox"
    );
    for username in ["two@example.test", "other@example.test"] {
        let other = browser.cookie(username);
        assert_eq!(
            browser
                .request(&format!("/messages/{id}/body"), Some(&other), None)
                .status,
            404
        );
    }
    browser.accounts.stack.replace("app");
    assert_eq!(browser.request("/account", Some(&cookie), None).status, 200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_reading_the_versioned_inbox_only_the_authenticated_account_sees_its_mail() {
    let accounts = Accounts::given();
    let local_id = accounts.store_message(b"Subject: API\r\n\r\nhello inbox");
    let owner = accounts.token(1, 1);
    let list = "/api/v1/mail/messages";
    let page = accounts.content(list, Some(&owner)).json();
    let message = &page["messages"][0];
    assert_eq!(message["localId"], local_id);
    assert_eq!(message["folder"], "inbox");

    let body = format!("{list}/{}/body", message["id"].as_str().unwrap());
    assert_eq!(
        accounts.content(&body, Some(&owner)).json()["text"],
        "hello inbox"
    );
    assert_eq!(
        accounts
            .content(&format!("{list}?position=25"), Some(&owner))
            .json()["messages"],
        json!([])
    );
    assert_eq!(
        accounts
            .content(&format!("{list}?position=10001"), Some(&owner))
            .status,
        400
    );

    for (tenant, account) in [(1, 2), (2, 1)] {
        let other = accounts.token(tenant, account);
        assert_eq!(
            accounts.content(list, Some(&other)).json()["messages"],
            json!([])
        );
        assert_eq!(accounts.content(&body, Some(&other)).status, 404);
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_password_is_wrong_unknown_or_disabled_login_fails_generically() {
    let browser = Browser::given();
    let wrong = random_password();
    for (username, attempt) in [
        ("one@example.test", wrong.as_str()),
        ("unknown@example.test", password()),
    ] {
        let response = browser.login(username, attempt);
        assert_eq!(response.status, 401);
        assert!(!response.headers.contains("Set-Cookie"));
        assert_eq!(response.body, "unauthorized\n");
    }
    browser.accounts.active(1, 1, false);
    assert_eq!(browser.login("one@example.test", password()).status, 401);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_sessions_are_revoked_expired_or_password_changes_access_stops() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    browser
        .request("/session/logout", Some(&cookie), Some(json!({})))
        .json();
    assert_eq!(browser.request("/account", Some(&cookie), None).status, 401);
    let expired = browser.cookie("one@example.test");
    browser
        .accounts
        .stack
        .sql("UPDATE justobox.browser_sessions SET last_seen=now()-interval '31 days'");
    assert_eq!(
        browser.request("/account", Some(&expired), None).status,
        401
    );
    let rotated = browser.cookie("one@example.test");
    browser
        .accounts
        .stack
        .sql("UPDATE justobox.password_credentials SET password_hash=password_hash");
    assert_eq!(
        browser.request("/account", Some(&rotated), None).status,
        401
    );
    let suspended = browser.cookie("one@example.test");
    browser.accounts.active(1, 1, false);
    browser.accounts.active(1, 1, true);
    assert_eq!(
        browser.request("/account", Some(&suspended), None).status,
        401
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_viewing_devices_and_events_only_the_accounts_sessions_are_visible_and_revocable() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let second = browser.cookie("one@example.test");
    let sessions = browser.request("/sessions", Some(&cookie), None).json();
    assert_eq!(sessions["sessions"].as_array().unwrap().len(), 2);
    assert_eq!(
        sessions["sessions"][0]["browser"],
        "Justobox acceptance browser"
    );
    assert!(sessions["sessions"][0]["ip"].is_string());
    let own = sessions["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["current"] == false)
        .unwrap()["id"]
        .clone();
    browser
        .request("/sessions/revoke", Some(&cookie), Some(json!({"id":own})))
        .json();
    assert_eq!(browser.request("/account", Some(&second), None).status, 401);
    let events = browser.request("/auth/events", Some(&cookie), None).json();
    assert!(events["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["event"] == "session_revoked"));
    assert!(!events.to_string().contains(password()));
    assert!(!events.to_string().contains("token_hash"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_another_accounts_session_id_is_known_revocation_is_denied() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    for username in ["two@example.test", "other@example.test"] {
        let foreign = browser.cookie(username);
        let id =
            browser.request("/sessions", Some(&foreign), None).json()["sessions"][0]["id"].clone();
        assert_eq!(
            browser
                .request("/sessions/revoke", Some(&cookie), Some(json!({"id":id})))
                .status,
            404
        );
        assert_eq!(
            browser.request("/account", Some(&foreign), None).status,
            200
        );
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_session_capacity_or_login_rate_is_exceeded_work_stays_bounded() {
    let browser = Browser::given();
    for _ in 0..8 {
        browser.cookie("one@example.test");
    }
    assert_eq!(browser.login("one@example.test", password()).status, 401);
    browser
        .accounts
        .stack
        .sql("UPDATE justobox.login_budget SET attempts=60");
    assert_eq!(browser.login("two@example.test", password()).status, 429);
    assert_eq!(browser.request("/live", None, None).status, 200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_is_down_browser_auth_fails_closed_and_recovers() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    browser.accounts.stack.compose(&["stop", "db"]);
    assert_eq!(browser.login("one@example.test", password()).status, 503);
    assert_eq!(browser.request("/account", Some(&cookie), None).status, 503);
    browser.accounts.stack.compose(&["start", "db"]);
    browser.accounts.stack.wait_ready(200);
    assert_eq!(browser.request("/account", Some(&cookie), None).status, 200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_sign_in_is_retried_only_the_latest_cookie_for_that_attempt_works() {
    let browser = Browser::given();
    let key = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let username = "one@example.test";
    let mut previous = None;
    for _ in 0..9 {
        let response = browser.login_with_key(username, password(), key);
        assert_eq!(response.status, 200, "{}", response.body);
        let cookie = response
            .headers
            .lines()
            .find_map(|line| line.strip_prefix("Set-Cookie: "))
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        if let Some(old) = previous.as_deref() {
            assert_eq!(browser.request("/account", Some(old), None).status, 401);
        }
        assert_eq!(browser.request("/account", Some(&cookie), None).status, 200);
        previous = Some(cookie);
    }
}
