use crate::fixture::Browser;
use tungstenite::Message;

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_an_unfinished_message_streams_continuously_revocation_still_disconnects_within_ten_seconds()
{
    use std::time::{Duration, Instant};
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let mut socket = browser.socket(&cookie).unwrap();
    socket.read().unwrap();
    socket
        .get_mut()
        .set_read_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    let fragments = crate::fixture::FragmentStream::start(socket.get_mut());
    browser
        .request(
            "/session/logout",
            Some(&cookie),
            Some(serde_json::json!({})),
        )
        .json();
    let start = Instant::now();
    let result = socket.read();
    drop(fragments);
    assert!(result.is_err());
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "revoked socket stayed open while fragmented input continued"
    );
    let fresh = browser.cookie("one@example.test");
    let mut replacements = Vec::new();
    for _ in 0..2 {
        let mut replacement = browser.socket(&fresh).unwrap();
        assert_eq!(replacement.read().unwrap(), Message::text("resync"));
        replacements.push(replacement);
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_transport_stalls_live_sockets_disconnect_without_waiting_for_database_completion()
{
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let mut socket = browser.socket(&cookie).unwrap();
    socket.read().unwrap();
    browser.accounts.stack.compose(&["pause", "db"]);
    let start = std::time::Instant::now();
    let response = socket.read();
    let elapsed = start.elapsed();
    browser.accounts.stack.compose(&["unpause", "db"]);
    assert!(response.is_err());
    assert!(elapsed < std::time::Duration::from_secs(10));
    browser.accounts.stack.wait_ready(200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_socket_origin_or_client_frames_are_unsafe_the_socket_is_rejected() {
    use std::io::Write;
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    for origin in [None, Some("null"), Some("http://foreign.test")] {
        assert!(browser.socket_from(&cookie, origin).is_err());
    }
    let mut unmasked = browser.socket(&cookie).unwrap();
    unmasked.read().unwrap();
    unmasked.get_mut().write_all(&[0x81, 1, b'x']).unwrap();
    assert!(unmasked.read().is_err());
    // Wait for the closed reservation to be returned by using the other available slot.
    let mut oversized = browser.socket(&cookie).unwrap();
    oversized.read().unwrap();
    oversized.send(Message::text("x".repeat(1025))).unwrap();
    assert!(oversized.read().is_err());
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_mail_commits_after_a_newer_identifier_the_socket_still_announces_it() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let mut socket = browser.socket(&cookie).unwrap();
    socket.read().unwrap();
    browser.with_earlier_uncommitted_mail(|| {
        browser
            .accounts
            .store_message(b"Subject: newer\r\n\r\ncommitted first");
        assert_eq!(socket.read().unwrap(), Message::text("resync"));
        assert_eq!(socket.read().unwrap(), Message::text("resync"));
    });
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_all_socket_workers_are_reserved_http_reads_stay_available_and_excess_upgrades_fail() {
    let browser = Browser::given();
    browser.accounts.stack.sql("INSERT INTO justobox.accounts (tenant_id, account_id, address, active) VALUES(1,3,'four@example.test',true),(1,4,'five@example.test',true); INSERT INTO justobox.auth_identities (tenant_id,account_id,method,subject) VALUES(1,3,'password','four@example.test'),(1,4,'password','five@example.test'); INSERT INTO justobox.password_credentials SELECT i.id,p.password_hash FROM justobox.auth_identities i CROSS JOIN (SELECT password_hash FROM justobox.password_credentials LIMIT 1) p WHERE i.subject IN ('four@example.test','five@example.test')");
    let mut sockets = Vec::new();
    for username in [
        "one@example.test",
        "two@example.test",
        "other@example.test",
        "four@example.test",
    ] {
        let cookie = browser.cookie(username);
        for _ in 0..2 {
            let mut socket = browser.socket(&cookie).unwrap();
            socket.read().unwrap();
            sockets.push(socket);
        }
    }
    let extra = browser.cookie("five@example.test");
    assert!(browser.socket(&extra).is_err());
    assert_eq!(browser.request("/account", Some(&extra), None).status, 200);
    assert_eq!(browser.request("/live", None, None).status, 200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_new_mail_arrives_the_scoped_socket_hints_and_reconnect_resynchronizes() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let mut socket = browser.socket(&cookie).unwrap();
    assert_eq!(socket.read().unwrap(), Message::text("resync"));
    browser
        .accounts
        .store_message(b"Subject: live\r\n\r\nnew mail");
    assert_eq!(socket.read().unwrap(), Message::text("resync"));
    drop(socket);
    let mut reconnected = browser.socket(&cookie).unwrap();
    assert_eq!(reconnected.read().unwrap(), Message::text("resync"));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_live_sockets_reach_the_account_limit_http_reads_still_work() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let mut sockets = Vec::new();
    for _ in 0..2 {
        let mut socket = browser.socket(&cookie).unwrap();
        assert_eq!(socket.read().unwrap(), Message::text("resync"));
        sockets.push(socket);
    }
    assert!(browser.socket(&cookie).is_err());
    assert_eq!(browser.request("/account", Some(&cookie), None).status, 200);
    assert_eq!(browser.request("/live", None, None).status, 200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_access_is_revoked_the_open_socket_disconnects_within_ten_seconds() {
    let browser = Browser::given();
    let cookie = browser.cookie("one@example.test");
    let mut socket = browser.socket(&cookie).unwrap();
    socket.read().unwrap();
    browser.accounts.active(1, 1, false);
    let start = std::time::Instant::now();
    assert!(socket.read().is_err());
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
}
