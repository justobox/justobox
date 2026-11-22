use crate::fixture::{Accounts, SmtpConversation};
use serde_json::json;

const MESSAGE: &str = concat!(
    "Subject: body and attachment\r\nMIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=parts\r\n\r\n",
    "--parts\r\nContent-Type: text/plain; charset=utf-8\r\n",
    "Content-Transfer-Encoding: quoted-printable\r\n\r\nHello =C3=A4!\r\n",
    "--parts\r\nContent-Type: application/octet-stream\r\n",
    "Content-Disposition: attachment; filename=report.bin\r\n",
    "Content-Transfer-Encoding: base64\r\n\r\nAP+AQUJD\r\n--parts--\r\n"
);

fn delivered() -> (Accounts, String, String) {
    let accounts = Accounts::given();
    let mut smtp = SmtpConversation::connect(&accounts.stack);
    assert!(smtp.envelope(b"one@example.test").starts_with(b"250"));
    assert!(smtp.send(MESSAGE.as_bytes()).starts_with(b"250"));
    let token = accounts.token(1, 1);
    let id = accounts.query(&token, json!({"accountId":"1"}))["ids"][0]
        .as_str()
        .unwrap()
        .to_string();
    (accounts, token, id)
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_mime_mail_is_delivered_its_body_and_exact_attachment_are_readable() {
    let (accounts, token, id) = delivered();
    let body = accounts
        .content(&format!("/messages/{id}/body"), Some(&token))
        .json();
    assert_eq!(body["text"], "Hello ä!");
    let attachment = &body["attachments"][0];
    assert_eq!(attachment["name"], "report.bin");
    assert_eq!(attachment["size"], 6);
    let reply = accounts.download(attachment["downloadUrl"].as_str().unwrap(), Some(&token));
    assert_eq!(reply.0, 200);
    assert_eq!(reply.2, b"\0\xff\x80ABC");
    assert!(reply
        .1
        .contains("Content-Disposition: attachment; filename=\"attachment.bin\""));
    assert!(reply.1.contains("X-Content-Type-Options: nosniff"));
    assert!(reply.1.contains("Content-Type: application/octet-stream"));
    assert!(reply.1.contains("Cache-Control: no-store"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_message_id_is_known_other_accounts_cannot_read_its_body_or_attachment() {
    let (accounts, token, id) = delivered();
    let body = accounts
        .content(&format!("/messages/{id}/body"), Some(&token))
        .json();
    let download = body["attachments"][0]["downloadUrl"].as_str().unwrap();
    for (tenant, account) in [(1, 2), (2, 1)] {
        let other = accounts.token(tenant, account);
        for path in [format!("/messages/{id}/body"), download.to_string()] {
            let reply = accounts.content(&path, Some(&other));
            assert_eq!(reply.status, 404);
            assert_eq!(reply.body, "not found\n");
        }
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_credentials_are_missing_revoked_or_suspended_content_access_stops() {
    let (accounts, token, id) = delivered();
    let body_path = format!("/messages/{id}/body");
    let body = accounts.content(&body_path, Some(&token)).json();
    let download = body["attachments"][0]["downloadUrl"].as_str().unwrap();
    for path in [&body_path, download] {
        assert_eq!(accounts.content(path, None).status, 401);
    }
    accounts.change_token(&token, "revoked=true");
    let suspended = accounts.token(1, 1);
    accounts.active(1, 1, false);
    for credential in [&token, &suspended] {
        for path in [&body_path, download] {
            assert_eq!(accounts.content(path, Some(credential)).status, 401);
        }
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_is_down_content_reads_fail_closed_and_recover() {
    let (accounts, token, id) = delivered();
    let body_path = format!("/messages/{id}/body");
    let body = accounts.content(&body_path, Some(&token)).json();
    let download = body["attachments"][0]["downloadUrl"].as_str().unwrap();
    accounts.stack.compose(&["stop", "db"]);
    for path in [&body_path, download] {
        assert_eq!(accounts.content(path, Some(&token)).status, 503);
    }
    accounts.stack.compose(&["start", "db"]);
    accounts.stack.wait_ready(200);
    assert_eq!(accounts.content(&body_path, Some(&token)).status, 200);
    assert_eq!(accounts.download(download, Some(&token)).0, 200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_mail_contains_active_html_only_inert_text_and_escaped_html_are_returned() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    let html = concat!(
        "Content-Type: text/html; charset=utf-8\r\n\r\n",
        "<p>Hello &amp; welcome</p><script>alert(1)</script>",
        "<img src='https://tracker.test/pixel' onerror='alert(2)'>",
        "<a href='javascript:alert(3)'>link</a>",
        "<style>@import url(https://tracker.test/css);</style>",
        "&lt;img src=x onerror=alert(4)&gt; &amp;lt;script&amp;gt;"
    );
    let id = accounts.store_message(html.as_bytes());
    let body = accounts
        .content(&format!("/messages/{id}/body"), Some(&token))
        .json();
    assert!(body["text"].as_str().unwrap().contains("Hello & welcome"));
    let safe = body["html"].as_str().unwrap();
    assert!(safe.starts_with("<pre>"));
    assert!(!safe.contains("<img"));
    assert!(!safe.contains("<script"));
    assert!(!safe.contains("<style"));
    assert!(!safe.contains("<a "));
    assert!(safe.contains("&lt;img"));
    assert!(safe.contains("&amp;lt;script&amp;gt;"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_mime_is_invalid_or_over_budget_content_is_rejected_and_service_stays_available() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    for message in invalid_messages() {
        let id = accounts.store_message(&message);
        let reply = accounts.content(&format!("/messages/{id}/body"), Some(&token));
        assert_eq!(reply.status, 422);
        assert_eq!(reply.body, "unsupported message\n");
        assert_eq!(accounts.content("/live", None).status, 200);
    }
}

fn invalid_messages() -> Vec<Vec<u8>> {
    let mut messages = vec![
        b"no MIME headers".to_vec(),
        format!(
            "Content-Type: text/plain\r\n\r\n{}",
            "x".repeat(1024 * 1024)
        )
        .into_bytes(),
        format!("Subject: long\r\n\r\n{}", "x".repeat(128 * 1024 + 1)).into_bytes(),
        format!("Subject: lines\r\n\r\n{}", "x\n".repeat(4097)).into_bytes(),
        b"Content-Type: application/octet-stream\r\nContent-Transfer-Encoding: base64\r\n\r\n!!!!"
            .to_vec(),
        b"Content-Type: message/rfc822\r\nContent-Transfer-Encoding: base64\r\n\r\nU3ViamVjdDogbmVzdGVkDQoNCmhlbGxv".to_vec(),
    ];
    let mut nested = "Subject: inner\r\n\r\nhello".to_string();
    for _ in 0..10 {
        nested = format!("Content-Type: message/rfc822\r\n\r\n{nested}");
    }
    messages.push(nested.into_bytes());
    messages
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_attachment_ids_are_missing_malformed_or_name_body_parts_downloads_are_denied() {
    let (accounts, token, id) = delivered();
    for path in [
        format!("/messages/{id}/attachments/0"),
        format!("/messages/{id}/attachments/1"),
        format!("/messages/{id}/attachments/999"),
        format!("/messages/{id}/attachments/-1"),
        "/messages/999999/body".into(),
        "/messages/999999/attachments/2".into(),
        "/messages/../body".into(),
    ] {
        assert_eq!(accounts.content(&path, Some(&token)).status, 404);
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_text_attachment_uses_a_legacy_charset_download_preserves_its_original_bytes() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    let message = concat!(
        "Content-Type: multipart/mixed; boundary=x\r\n\r\n",
        "--x\r\nContent-Type: text/plain\r\n\r\nbody\r\n",
        "--x\r\nContent-Type: text/plain; charset=iso-8859-1\r\n",
        "Content-Disposition: attachment; filename=legacy.txt\r\n",
        "Content-Transfer-Encoding: base64\r\n\r\n6Q==\r\n--x--\r\n"
    );
    let id = accounts.store_message(message.as_bytes());
    let body = accounts
        .content(&format!("/messages/{id}/body"), Some(&token))
        .json();
    let attachment = &body["attachments"][0];
    assert_eq!(attachment["size"], 1);
    let reply = accounts.download(attachment["downloadUrl"].as_str().unwrap(), Some(&token));
    assert_eq!(reply.0, 200);
    assert_eq!(reply.2, [0xe9]);
}
