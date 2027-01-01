use crate::fixture::{wire, Accounts, Browser, HttpResponse, Relay, RelayMode, Stack};
use object_store::{path::Path, ObjectStore};

const KEY: &str = "0123456789abcdef0123456789abcdef";
const DISCARDED: &str = "fedcba9876543210fedcba9876543210";

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn received_mail_with_an_attachment_moves_to_s3_and_remains_downloadable() {
    let browser = Browser::provision(Accounts::provision(Stack::start_with_storage()));
    let cookie = browser.cookie("one@example.test");
    let stack = &browser.accounts.stack;

    stack.compose(&["pause", "app"]);
    let conflict = browser.deliver();
    occupy_archive_key(stack, &conflict);
    let id = browser.deliver();
    stack.compose(&["unpause", "app"]);
    wait_for_archive(stack, &id);
    let response = browser.request(&format!("/messages/{id}/body"), Some(&cookie), None);

    assert_eq!(response.status, 200, "{}", response.body);
    assert_eq!(
        stack
            .sql(&format!(
                "SELECT raw_message IS NOT NULL FROM justobox.messages WHERE id = {conflict}"
            ))
            .trim(),
        "t"
    );
    let body = response.json();
    let link = body["attachments"][0]["downloadUrl"].as_str().unwrap();
    assert_eq!(browser.download(link, &cookie).2, [0, 255, 128, 65, 66, 67]);
    let foreign = browser.cookie("other@example.test");
    assert_eq!(browser.download(link, &foreign).0, 404);
}

fn occupy_archive_key(stack: &Stack, id: &str) {
    let digest = stack.sql(&format!(
        "SELECT encode(sha256(raw_message), 'hex') FROM justobox.messages WHERE id = {id}"
    ));
    let key = Path::from(format!("mailbox/1/1/{id}/{}", digest.trim()));
    let store = stack.storage().store("attachments");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime
        .block_on(store.put(&key, "conflicting fixture object".into()))
        .unwrap();
}

fn wait_for_archive(stack: &Stack, id: &str) {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(60);
    while stack
        .sql(&format!(
            "SELECT raw_message IS NULL FROM justobox.messages WHERE id = {id}"
        ))
        .trim()
        != "t"
    {
        assert!(Instant::now() < deadline, "message was not moved to S3");
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn an_uploaded_file_is_staged_in_s3_and_retry_preserves_its_bytes() {
    let browser = Browser::provision(Accounts::provision(Stack::start_with_storage()));
    let cookie = browser.cookie("one@example.test");
    let file = r#"{"tenantId":"1","accountId":"1","filename":"example.bin","data":"AAH+/w=="}"#;

    let first = upload(&browser, &cookie, file);
    let replay = upload(&browser, &cookie, file);
    let changed = upload(
        &browser,
        &cookie,
        r#"{"tenantId":"1","accountId":"1","filename":"example.bin","data":"AQ=="}"#,
    );

    assert_eq!(
        first.status,
        200,
        "{}\n{}",
        first.body,
        if first.status == 200 {
            String::new()
        } else {
            browser.accounts.stack.compose(&["logs", "app"])
        }
    );
    assert_eq!(replay.status, 200, "{}", replay.body);
    assert_eq!(first.json(), replay.json());
    assert_eq!(changed.status, 409);
    assert_object(&browser.accounts.stack, &[0, 1, 254, 255]);
    assert_eq!(
        post(&browser, &cookie, "/compose/attachments", DISCARDED, file).status,
        200
    );
    let discarded = object_path(&browser.accounts.stack, DISCARDED);
    assert_attachment_delivery(&browser, &cookie);
    assert_discarded_object_collected(&browser.accounts.stack, &discarded);
}

fn assert_attachment_delivery(browser: &Browser, sender: &str) {
    let other = browser.cookie("other@example.test");
    let recipient = browser.cookie("two@example.test");
    assert_eq!(send(browser, &other, "2").status, 422);

    let accepted = send(browser, sender, "1");
    assert_eq!(accepted.status, 200, "{}", accepted.body);
    let stack = &browser.accounts.stack;
    assert_eq!(
        stack
            .sql("SELECT count(*) FROM justobox.outbound_queue")
            .trim(),
        "1"
    );
    let expired = stack.sql(&format!(
        "SELECT expires_at <= now() FROM justobox.attachment_uploads WHERE id = '{DISCARDED}'"
    ));
    assert_eq!(expired.trim(), "t");
    assert_local_download(browser, &recipient);
    assert_sent_download(browser, sender, accepted.json()["sendId"].as_str().unwrap());
    stack.compose(&["pause", "rustfs"]);
    let replay = send(browser, sender, "1");
    assert_eq!(replay.status, 200);
    assert_eq!(replay.json()["sendId"], accepted.json()["sendId"]);
    assert_external_attachment(browser);
    stack.compose(&["unpause", "rustfs"]);
}

fn assert_sent_download(browser: &Browser, cookie: &str, id: &str) {
    let body = browser.request(&format!("/sent/message/{id}"), Some(cookie), None);
    assert_eq!(body.status, 200, "{}", body.body);
    let body = body.json();
    let path = body["attachments"][0]["downloadUrl"].as_str().unwrap();
    assert_eq!(browser.download(path, cookie).2, [0, 1, 254, 255]);
}

fn assert_discarded_object_collected(stack: &Stack, object: &Path) {
    use std::time::{Duration, Instant};
    stack.sql(&format!(
        "UPDATE justobox.attachment_uploads SET expires_at = now() - interval '2 hours' WHERE id IN ('{KEY}', '{DISCARDED}')"
    ));
    let deadline = Instant::now() + Duration::from_secs(60);
    while stack
        .sql(&format!(
            "SELECT count(*) FROM justobox.attachment_uploads WHERE id = '{DISCARDED}'"
        ))
        .trim()
        != "0"
    {
        assert!(
            Instant::now() < deadline,
            "discarded upload was not collected"
        );
        std::thread::sleep(Duration::from_secs(1));
    }
    let store = stack.storage().store("attachments");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let result = runtime.block_on(store.get(object));
    assert!(
        matches!(&result, Err(object_store::Error::NotFound { .. })),
        "discarded object lookup: {result:?}"
    );
    assert_object(stack, &[0, 1, 254, 255]);
}

fn assert_local_download(browser: &Browser, recipient: &str) {
    let stack = &browser.accounts.stack;
    let id = stack.sql("SELECT id FROM justobox.messages WHERE tenant_id=1 AND account_id=2");
    let body = browser.request(
        &format!("/messages/{}/body", id.trim()),
        Some(recipient),
        None,
    );
    assert_eq!(body.status, 200, "{}", body.body);
    assert_eq!(body.json()["attachments"][0]["name"], "example.bin");
    let path = body.json()["attachments"][0]["downloadUrl"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(browser.download(&path, recipient).2, [0, 1, 254, 255]);
}

fn assert_external_attachment(browser: &Browser) {
    let stack = &browser.accounts.stack;
    let token = browser.accounts.token(1, 1);
    let relay = Relay::given(RelayMode::Accept);
    stack.sql("UPDATE justobox.outbound_queue SET created_at=now()-interval '1 minute'");
    stack.outbound_once(&token, &relay.address);
    let delivered = relay.delivered.lock().unwrap();
    let [message] = delivered.as_slice() else {
        panic!("expected one external message")
    };
    let parsed = mail_parser::MessageParser::default()
        .parse(message)
        .unwrap();
    let attachment = parsed.attachment(0).expect("delivered attachment");
    assert_eq!(attachment.contents(), [0, 1, 254, 255]);
}

fn send(browser: &Browser, cookie: &str, tenant: &str) -> HttpResponse {
    let body = serde_json::json!({
        "tenantId": tenant, "accountId": "1", "recipients": ["two@example.test", "remote@provider.test"],
        "subject": "Attachment", "message": "See attached.", "attachmentIds": [KEY],
        "discardAttachmentIds": [DISCARDED]
    })
    .to_string();
    post(browser, cookie, "/compose", KEY, &body)
}

fn upload(browser: &Browser, cookie: &str, body: &str) -> HttpResponse {
    post(browser, cookie, "/compose/attachments", KEY, body)
}

fn post(
    browser: &Browser,
    cookie: &str,
    path: &str,
    request_key: &str,
    body: &str,
) -> HttpResponse {
    let stack = &browser.accounts.stack;
    let origin = stack.browser_origin();
    let request = format!(
        "POST {path} HTTP/1.1\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nIdempotency-Key: {request_key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    wire(stack, request.as_bytes())
}

fn assert_object(stack: &Stack, expected: &[u8]) {
    let storage = stack.storage();
    assert!(storage.check_bucket("attachments").status.success());
    let store = storage.store("attachments");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let key = object_path(stack, KEY);
    let bytes = runtime.block_on(async { store.get(&key).await.unwrap().bytes().await.unwrap() });
    assert_eq!(bytes.as_ref(), expected);
}

fn object_path(stack: &Stack, id: &str) -> Path {
    let token = stack.sql(&format!(
        "SELECT object_token FROM justobox.attachment_uploads WHERE id = '{id}'"
    ));
    Path::from(format!("outbound/1/1/{}", token.trim()))
}
