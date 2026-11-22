use crate::fixture::Accounts;
use serde_json::{json, Value};

fn owner_query(accounts: &Accounts, token: &str, extra: Value) -> Value {
    let mut args = json!({"accountId":"1"});
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    accounts.query(token, args)
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_mail_is_delivered_the_account_can_list_its_inbox_and_read_metadata() {
    let accounts = Accounts::given_mail();
    let token = accounts.token(1, 1);
    let result = accounts.invoke(&token, "Mailbox/get", json!({"accountId":"1"}));
    assert_eq!(result[0], "Mailbox/get");
    assert_eq!(result[1]["list"][0]["id"], "inbox");
    let page = owner_query(&accounts, &token, json!({"limit":1}));
    let message = accounts.get(&token, page["ids"].clone())["list"][0].clone();
    assert_eq!(message["size"], b"Subject: local mail".len());
    assert_eq!(message["mailboxIds"], json!({"inbox":true}));
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_pages_are_requested_each_page_is_bounded_and_has_no_duplicates() {
    let accounts = Accounts::given_mail();
    let token = accounts.token(1, 1);
    let first = owner_query(&accounts, &token, json!({}));
    let second = owner_query(&accounts, &token, json!({"position":100}));
    let ids = first["ids"].as_array().unwrap();
    assert_eq!(ids.len(), 100);
    assert_eq!(second["ids"].as_array().unwrap().len(), 5);
    assert!(second["ids"]
        .as_array()
        .unwrap()
        .iter()
        .all(|id| !ids.contains(id)));
    assert_eq!(first["queryState"], second["queryState"]);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_identifiers_belong_to_other_accounts_they_are_not_found() {
    let accounts = Accounts::given_mail();
    let owner = accounts.token(1, 1);
    for (tenant, account) in [(1, 2), (2, 1)] {
        let token = accounts.token(tenant, account);
        let other = accounts.query(&token, json!({"accountId":account.to_string()}));
        let result = accounts.get(&owner, other["ids"].clone());
        assert_eq!(result["list"], json!([]));
        assert_eq!(result["notFound"], other["ids"]);
    }
    assert_eq!(
        accounts.invoke(&owner, "Mailbox/get", json!({"accountId":"2"}))[1],
        json!({"type":"accountNotFound"})
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_authentication_is_missing_expired_revoked_or_suspended_mail_reads_are_denied() {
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
        assert_eq!(accounts.exchange(token, json!([])).status, 401);
    }
    let valid = accounts.token(1, 1);
    accounts.active(1, 1, false);
    assert_eq!(accounts.exchange(Some(&valid), json!([])).status, 401);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_database_is_unavailable_mail_reads_fail_closed_and_recover() {
    let accounts = Accounts::given_mail();
    let token = accounts.token(1, 1);
    accounts.stack.compose(&["stop", "db"]);
    assert_eq!(accounts.exchange(Some(&token), json!([])).status, 503);
    accounts.stack.compose(&["start", "db"]);
    accounts.stack.wait_ready(200);
    assert!(!owner_query(&accounts, &token, json!({}))["ids"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_arguments_are_unsupported_or_exceed_limits_they_are_rejected() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    for extra in [
        json!({"limit":101}),
        json!({"position":-1}),
        json!({"position":10001}),
        json!({"filter":{}}),
    ] {
        assert_eq!(
            owner_query(&accounts, &token, extra)["type"],
            "invalidArguments"
        );
    }
    assert_eq!(
        accounts.get(&token, json!(vec!["1"; 101]))["type"],
        "requestTooLarge"
    );
    assert_eq!(
        accounts.invoke(&token, "Email/set", json!({"accountId":"1"}))[1],
        json!({"type":"unknownMethod"})
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_properties_or_ids_are_selected_only_requested_records_and_fields_are_returned() {
    let accounts = Accounts::given_mail();
    let token = accounts.token(1, 1);
    let id = owner_query(&accounts, &token, json!({"limit":1}))["ids"][0].clone();
    let result = accounts.invoke(
        &token,
        "Email/get",
        json!({"accountId":"1","ids":[id,id,"missing"],"properties":[]}),
    );
    assert_eq!(result[1]["list"], json!([{ "id":id }]));
    assert_eq!(result[1]["notFound"], json!(["missing"]));
    assert_eq!(accounts.get(&token, json!([]))["list"], json!([]));
    assert_eq!(
        owner_query(&accounts, &token, json!({"limit":0}))["ids"],
        json!([])
    );
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_arguments_have_wrong_types_or_unsupported_properties_the_method_fails() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    for extra in [
        json!({"ids":null}),
        json!({"ids":[1]}),
        json!({"ids":[],"properties":["bodyValues"]}),
    ] {
        let mut args = json!({"accountId":"1"});
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        assert_eq!(
            accounts.invoke(&token, "Email/get", args)[1],
            json!({"type":"invalidArguments"})
        );
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_the_request_envelope_is_malformed_or_has_too_many_calls_it_is_rejected() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    for calls in [
        json!([[]]),
        json!([["Email/get", [], "id"]]),
        json!([["Email/get", {}, 1]]),
        json!(vec![json!(["Mailbox/get",{"accountId":"1"},"id"]); 17]),
    ] {
        assert_eq!(accounts.exchange(Some(&token), calls).status, 400);
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_http_framing_is_ambiguous_or_the_body_is_incomplete_it_is_rejected() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    for content in [
        &b"Content-Length: 1\r\nContent-Length: 1\r\n\r\nx"[..],
        b"Transfer-Encoding: chunked\r\n\r\n0\r\n\r\n",
        b"Content-Length: +1\r\n\r\nx",
        b"Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{",
        b"Content-Type: application/json\r\nContent-Length: 1\r\n\r\nx",
    ] {
        assert_eq!(accounts.wire(&token, content).status, 400);
    }
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_a_body_exceeds_the_budget_or_uses_another_media_type_it_is_rejected() {
    let accounts = Accounts::given();
    let token = accounts.token(1, 1);
    assert_eq!(
        accounts
            .wire(&token, b"Content-Length: 16385\r\n\r\n")
            .status,
        413
    );
    assert_eq!(
        accounts
            .wire(&token, b"Content-Type: text/html\r\n\r\n")
            .status,
        415
    );
}
