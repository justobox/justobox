use crate::fixture::{wire, Browser, HttpResponse, Relay, RelayMode};
use serde_json::json;

const SUBJECT: &str = "h\u{e9}llo";
const KEY: &str = "0123456789abcdef0123456789abcdef";

fn send(
    browser: &Browser,
    cookie: &str,
    origin: &str,
    subject: &str,
    recipient: &str,
    tenant: &str,
) -> HttpResponse {
    let body = json!({
        "tenantId": tenant, "accountId": "1",
        "recipients": ["two@example.test"],
        "cc": ["one@example.test", "two@example.test"],
        "bcc": [recipient, "two@example.test"],
        "subject": subject,
        "message": "hello from compose"
    })
    .to_string();
    let request = format!(
        "POST /compose HTTP/1.1\r\nHost: localhost\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nIdempotency-Key: {KEY}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    wire(&browser.accounts.stack, request.as_bytes())
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_browser_send_is_retried_only_one_copy_reaches_each_route() {
    let browser = Browser::given();
    let stack = &browser.accounts.stack;
    let unauthenticated = wire(stack, b"POST /compose HTTP/1.1\r\n\r\n");
    assert_eq!(unauthenticated.status, 401);
    let origin = stack.browser_origin();
    let cookie = browser.cookie("one@example.test");
    let rejected = |cookie, origin, subject, recipient, tenant| {
        send(&browser, cookie, origin, subject, recipient, tenant).status
    };
    const REMOTE: &str = "remote@provider.test";
    assert_eq!(
        rejected(&cookie, "https://foreign.test", "hello", REMOTE, "1"),
        403
    );
    assert_eq!(
        rejected(&cookie, origin, "typo", "typo@example.test", "1"),
        422
    );
    assert_concurrent_replay(&browser, &cookie);
    assert_eq!(rejected(&cookie, origin, "changed", REMOTE, "1"), 409);
    let other = browser.cookie("other@example.test");
    assert_eq!(rejected(&other, origin, "hello", REMOTE, "1"), 409);
    assert_eq!(rejected(&other, origin, "hello", REMOTE, "2"), 422);
    assert_eq!(
        stack
            .sql("SELECT account_id,count(*) FROM justobox.messages GROUP BY account_id ORDER BY account_id")
            .trim(),
        "1|1\n2|1"
    );
    assert_eq!(
        stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "1"
    );
    assert_blind_recipient_history(&browser);
    assert_visible_recipient_cannot_read_blind_addresses(&browser);
    assert_relay_delivery(&browser);
}

fn assert_blind_recipient_history(browser: &Browser) {
    let stack = &browser.accounts.stack;
    assert_eq!(
        stack
            .sql("SELECT recipient,role FROM justobox.sent_recipients ORDER BY recipient")
            .trim(),
        "one@example.test|cc\nremote@provider.test|bcc\ntwo@example.test|to"
    );
    assert_eq!(
        stack.sql("SELECT position('remote@provider.test' in convert_from(raw_message,'UTF8')) FROM justobox.outbound_queue").trim(),
        "0"
    );
}

fn assert_visible_recipient_cannot_read_blind_addresses(browser: &Browser) {
    let stack = &browser.accounts.stack;
    let id = stack.sql("SELECT id FROM justobox.messages WHERE tenant_id=1 AND account_id=2");
    let cookie = browser.cookie("two@example.test");
    let message = browser.request(
        &format!("/messages/{}/body", id.trim()),
        Some(&cookie),
        None,
    );

    assert_eq!(message.status, 200, "{}", message.body);
    assert_eq!(message.json()["text"], "hello from compose");
    assert!(!message.body.contains("remote@provider.test"));
    let raw = stack.sql("SELECT convert_from(raw_message,'UTF8') FROM justobox.messages WHERE tenant_id=1 AND account_id=2");
    assert!(raw.contains("To: two@example.test"));
    assert!(raw.contains("Cc: one@example.test"));
    assert!(!raw.contains("remote@provider.test"));
}

fn assert_concurrent_replay(browser: &Browser, cookie: &str) {
    let origin = browser.accounts.stack.browser_origin();
    std::thread::scope(|threads| {
        let first = threads.spawn(|| {
            send(
                browser,
                cookie,
                origin,
                SUBJECT,
                "remote@provider.test",
                "1",
            )
        });
        let second = send(
            browser,
            cookie,
            origin,
            SUBJECT,
            "remote@provider.test",
            "1",
        );
        let responses = [first.join().unwrap(), second];
        let [first, second] = responses.each_ref().map(HttpResponse::json);
        assert_eq!(first["sendId"], second["sendId"]);
        for (response, body) in responses.into_iter().zip([first, second]) {
            assert_eq!(response.status, 200, "{}", response.body);
            assert_eq!(body["local"], 2);
            assert_eq!(body["queued"], 1);
            assert!(body["sendId"].is_string());
        }
    });
}

fn assert_relay_delivery(browser: &Browser) {
    let stack = &browser.accounts.stack;
    let token = browser.accounts.token(1, 1);
    stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '1 minute'");
    stack.outbound_once(&token, "127.0.0.1:1");
    assert_eq!(
        stack
            .sql("SELECT status,attempts FROM justobox.outbound_deliveries")
            .trim(),
        "pending|1"
    );
    stack.sql("UPDATE justobox.outbound_deliveries SET next_attempt_at=now()-interval '1 second'");
    let relay = Relay::given(RelayMode::Accept);
    stack.outbound_once(&token, &relay.address);
    assert_eq!(
        stack
            .sql("SELECT recipient,status FROM justobox.outbound_deliveries")
            .trim(),
        "remote@provider.test|delivered"
    );
    let delivered = relay.delivered.lock().unwrap();
    let [message] = delivered.as_slice() else {
        panic!("expected one relay message");
    };
    let parsed = mail_parser::MessageParser::default()
        .parse(message)
        .unwrap();
    assert_eq!(parsed.subject(), Some(SUBJECT));
    let raw = std::str::from_utf8(message).unwrap();
    assert!(raw.contains("Cc: one@example.test\r\n"));
    assert!(!raw.contains("remote@provider.test"));
    assert_eq!(parsed.body_text(0).unwrap().trim(), "hello from compose");
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_large_supported_message_is_sent_through_the_published_port() {
    let mut browser = Browser::given();
    browser.accounts.stack.enable_browser();
    let stack = &browser.accounts.stack;
    let cookie = browser.cookie("one@example.test");
    let origin = stack.browser_origin();
    let body = json!({
        "tenantId": "1", "accountId": "1",
        "recipients": ["two@example.test"],
        "subject": SUBJECT,
        "message": "a".repeat(32 * 1024),
    })
    .to_string();
    let request = format!(
        "POST /compose HTTP/1.1\r\nHost: localhost\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nIdempotency-Key: {KEY}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let response = wire(stack, request.as_bytes());
    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(response.json()["local"], 1);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn a_full_external_queue_rolls_back_mixed_delivery_and_allows_retry() {
    let browser = Browser::given();
    let stack = &browser.accounts.stack;
    stack.sql("INSERT INTO justobox.outbound_queue(tenant_id,account_id,sender,recipients,raw_message)
        SELECT 1,1,'one@example.test',ARRAY['remote@provider.test'],'queued' FROM generate_series(1,100)");
    let cookie = browser.cookie("one@example.test");
    let submit = || {
        send(
            &browser,
            &cookie,
            stack.browser_origin(),
            SUBJECT,
            "remote@provider.test",
            "1",
        )
    };
    assert_eq!(submit().status, 429);
    assert_eq!(stack.sql("SELECT (SELECT count(*) FROM justobox.messages), (SELECT count(*) FROM justobox.sent_messages)").trim(), "0|0");
    stack.sql("UPDATE justobox.outbound_queue SET completed_at=now() WHERE id=(SELECT min(id) FROM justobox.outbound_queue)");
    let accepted = submit();
    assert_eq!(accepted.status, 200, "{}", accepted.body);
    assert_eq!(accepted.json()["local"], 2);
    assert_eq!(accepted.json()["queued"], 1);
}
