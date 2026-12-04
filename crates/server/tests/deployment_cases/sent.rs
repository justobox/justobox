use crate::fixture::{wire, Browser, HttpResponse};
use serde_json::json;

const KEY: &str = "0123456789abcdef0123456789abcdef";

fn send(browser: &Browser, cookie: &str, key: &str) -> HttpResponse {
    let origin = browser.accounts.stack.browser_origin();
    let body = json!({
        "tenantId": "1", "accountId": "1",
        "recipients": ["two@example.test"],
        "bcc": ["remote@provider.test"],
        "subject": "sent subject",
        "message": "sent body"
    })
    .to_string();
    let request = format!(
        "POST /compose HTTP/1.1\r\nHost: localhost\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nIdempotency-Key: {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    wire(&browser.accounts.stack, request.as_bytes())
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_send_is_accepted_the_sender_reads_it_in_sent_with_outcomes() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let accepted = send(&browser, &cookie, KEY);
    assert_eq!(accepted.status, 200, "{}", accepted.body);
    let send_id = accepted.json()["sendId"]
        .as_str()
        .expect("accepted send returns a sendId")
        .to_string();
    assert_eq!(send(&browser, &cookie, KEY).json()["sendId"], send_id);
    let path = format!("/sent/message/{send_id}");
    for address in ["two@example.test", "other@example.test"] {
        let other = browser.cookie(address);
        assert_eq!(
            browser.request("/sent", Some(&other), None).json()["sends"],
            json!([])
        );
        assert_eq!(browser.request(&path, Some(&other), None).status, 404);
    }
    assert_eq!(browser.request(&path, None, None).status, 401);
    assert_eq!(
        browser.request(&path, Some(&cookie), None).json()["text"],
        "sent body"
    );
    assert_initial_outcomes(&browser, &cookie, &send_id);
    assert_outcome_survives_queue_cleanup(&browser, &cookie);
    assert_cancelled_and_expired_outcomes(&browser, &cookie);
    assert_sent_retention(&browser, &cookie, &path);
}

fn assert_initial_outcomes(browser: &Browser, cookie: &str, send_id: &str) {
    let sent = browser.request("/sent", Some(cookie), None);
    assert_eq!(sent.status, 200, "{}", sent.body);
    let sends = sent.json()["sends"]
        .as_array()
        .expect("sends array")
        .clone();
    let entry = sends
        .iter()
        .find(|item| item["id"].as_str() == Some(send_id))
        .expect("the accepted send appears in Sent");
    assert_eq!(entry["subject"].as_str(), Some("sent subject"));
    let recipients = entry["recipients"].as_array().expect("recipients");
    let local = recipients
        .iter()
        .find(|r| r["address"].as_str() == Some("two@example.test"))
        .expect("local recipient present");
    assert_eq!(local["kind"].as_str(), Some("local"));
    assert_eq!(local["status"].as_str(), Some("delivered"));
    let remote = recipients
        .iter()
        .find(|r| r["address"].as_str() == Some("remote@provider.test"))
        .expect("remote recipient present");
    assert_eq!(remote["kind"].as_str(), Some("remote"));
    assert_eq!(remote["role"].as_str(), Some("bcc"));
    assert_eq!(remote["status"].as_str(), Some("pending"));
}

fn assert_outcome_survives_queue_cleanup(browser: &Browser, cookie: &str) {
    let stack = &browser.accounts.stack;
    let token = browser.accounts.token(1, 1);
    let relay = crate::fixture::Relay::given(crate::fixture::RelayMode::Accept);
    stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '1 minute'");
    stack.outbound_once(&token, "127.0.0.1:1");
    let sent = || browser.request("/sent", Some(cookie), None).json();
    assert_eq!(sent()["sends"][0]["recipients"][0]["attempts"], 1);
    stack.sql("UPDATE justobox.outbound_deliveries SET next_attempt_at=now()-interval '1 second'");
    stack.outbound_once(&token, &relay.address);
    stack.sql("UPDATE justobox.outbound_queue SET completed_at=now()-interval '8 days'");
    stack.outbound_once(&token, &relay.address);
    assert_eq!(
        stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "0"
    );
    let page = sent();
    let remote = &page["sends"][0]["recipients"][0];
    assert_eq!(remote["address"], "remote@provider.test");
    assert_eq!(remote["status"], "delivered");
    assert_eq!(remote["lastCode"], 250);
}

fn assert_cancelled_and_expired_outcomes(browser: &Browser, cookie: &str) {
    let stack = &browser.accounts.stack;
    let token = browser.accounts.token(1, 1);
    assert_eq!(
        send(browser, cookie, "1123456789abcdef0123456789abcdef").status,
        200
    );
    let queue_id = stack.sql("SELECT max(id) FROM justobox.outbound_queue");
    assert!(stack.cancel_outbound(&token, queue_id.trim()));
    let page = || browser.request("/sent", Some(cookie), None).json();
    assert_eq!(page()["sends"][0]["recipients"][0]["status"], "cancelled");
    assert_eq!(page()["sends"][0]["recipients"][1]["status"], "delivered");

    assert_eq!(
        send(browser, cookie, "2123456789abcdef0123456789abcdef").status,
        200
    );
    stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '3 days' WHERE completed_at IS NULL");
    stack.outbound_once(&token, "127.0.0.1:1");
    assert_eq!(page()["sends"][0]["recipients"][0]["status"], "failed");
}

fn assert_sent_retention(browser: &Browser, cookie: &str, path: &str) {
    let stack = &browser.accounts.stack;
    stack.sql("UPDATE justobox.sent_messages SET created_at=now()-interval '31 days'");
    assert_eq!(
        browser.request("/sent", Some(cookie), None).json()["sends"],
        json!([])
    );
    assert_eq!(browser.request(path, Some(cookie), None).status, 404);
    let token = browser.accounts.token(1, 1);
    stack.outbound_once(&token, "127.0.0.1:1");
    assert_eq!(
        stack
            .sql("SELECT count(*) FROM justobox.sent_messages")
            .trim(),
        "0"
    );
    assert_eq!(
        stack
            .sql("SELECT count(*) FROM justobox.sent_recipients")
            .trim(),
        "0"
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn browser_undo_stops_only_the_owners_pending_external_recipients() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let foreign = browser.cookie("two@example.test");
    let accepted = send(&browser, &cookie, KEY);
    assert_eq!(accepted.status, 200, "{}", accepted.body);
    let result = accepted.json();
    let id = result["sendId"].as_str().unwrap();
    assert!(result["undoUntil"].is_string());
    assert!((1..=10_000).contains(&result["undoRemainingMs"].as_i64().unwrap()));
    assert_eq!(undo(&browser, &foreign, id).status, 404);
    let stopped = undo(&browser, &cookie, id);
    assert_eq!(stopped.status, 200, "{}", stopped.body);
    let recipients = stopped.json();
    assert_eq!(recipients[0]["status"], "cancelled");
    assert_eq!(recipients[1]["status"], "delivered");
    assert_eq!(undo(&browser, &cookie, id).json(), recipients);
    assert_eq!(
        browser.request("/sent", Some(&cookie), None).json()["sends"][0]["recipients"],
        recipients
    );
    assert_worker_honors_browser_undo(&browser);
    assert_undo_leaves_expired_requests_pending(&browser, &cookie);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn browser_and_worker_honor_the_database_outbound_policy() {
    let browser = Browser::given();
    let stack = &browser.accounts.stack;
    let cookie = browser.cookie("one@example.test");
    stack.sql("UPDATE justobox.outbound_policy SET undo_seconds=120,sent_retention_days=60");
    stack.compose(&["run", "--rm", "--no-deps", "migrate"]);
    let accepted = send(&browser, &cookie, KEY).json();
    let id = accepted["sendId"].as_str().unwrap();
    assert!(accepted["undoRemainingMs"].as_i64().unwrap() > 10_000);
    stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '30 seconds'; UPDATE justobox.sent_messages SET created_at=now()-interval '45 days'");
    let token = browser.accounts.token(1, 1);
    stack.outbound_once(&token, "127.0.0.1:1");
    assert_eq!(
        stack
            .sql("SELECT attempts FROM justobox.outbound_deliveries")
            .trim(),
        "0"
    );
    assert_eq!(
        browser.request("/sent", Some(&cookie), None).json()["sends"][0]["id"],
        id
    );
    assert_eq!(
        browser
            .request(&format!("/sent/message/{id}"), Some(&cookie), None)
            .status,
        200
    );
    assert_eq!(undo(&browser, &cookie, id).json()[0]["status"], "cancelled");
}

fn assert_worker_honors_browser_undo(browser: &Browser) {
    let stack = &browser.accounts.stack;
    assert_eq!(
        stack.sql("SELECT count(*) FROM pg_proc WHERE pronamespace='justobox'::regnamespace AND proname IN ('browser_undo_authorize','browser_undo_allowed','outbound_undo_deadline','preserve_outbound_attempt')").trim(),
        "0"
    );
    let token = browser.accounts.token(1, 1);
    stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '1 minute'");
    stack.outbound_once(&token, "127.0.0.1:1");
    assert_eq!(
        stack
            .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
            .trim(),
        "cancelled|0"
    );
}

fn assert_undo_leaves_expired_requests_pending(browser: &Browser, cookie: &str) {
    let accepted = send(browser, cookie, "3123456789abcdef0123456789abcdef").json();
    let id = accepted["sendId"].as_str().unwrap();
    browser.accounts.stack.sql(
        "UPDATE justobox.outbound_queue SET created_at=now()-interval '1 minute' WHERE completed_at IS NULL",
    );
    assert_eq!(undo(browser, cookie, id).json()[0]["status"], "pending");
}

fn undo(browser: &Browser, cookie: &str, id: &str) -> HttpResponse {
    let stack = &browser.accounts.stack;
    let origin = stack.browser_origin();
    wire(
        stack,
        format!(
            "POST /compose/undo/{id} HTTP/1.1\r\nHost: localhost\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nContent-Length: 0\r\n\r\n"
        ).as_bytes(),
    )
}
