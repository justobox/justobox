use super::support::Service;

#[test]
fn when_live_updates_have_no_session_no_upgrade_is_granted() {
    let service = Service::given_database_is_unavailable();
    assert!(service
        .request("GET", "/events")
        .starts_with("HTTP/1.1 401"));
}

#[test]
fn when_opening_the_inbox_a_password_form_and_local_scripts_are_served() {
    let service = Service::given_database_is_unavailable();
    let response = service.request("GET", "/");
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains("autocomplete=\"current-password\""));
    assert!(response.contains("/assets/inbox.js"));
    assert!(response.contains("frame-ancestors 'none'"));
    assert!(!response.contains("'unsafe-eval'"));
    for asset in ["/assets/inbox.js", "/assets/inbox.css", "/assets/alpine.js"] {
        assert!(service.request("GET", asset).starts_with("HTTP/1.1 200"));
    }
}

#[test]
fn when_login_origin_is_missing_or_foreign_the_request_is_denied() {
    let service = Service::given_database_is_unavailable();
    for origin in ["", "Origin: null\r\n", "Origin: http://foreign.test\r\n"] {
        let request = format!("POST /session HTTP/1.1\r\n{origin}Content-Type: application/json\r\nContent-Length: 2\r\n\r\n{{}}");
        assert!(service
            .raw_request(request.as_bytes())
            .starts_with("HTTP/1.1 403"));
    }
}

#[test]
fn when_session_cookie_is_malformed_or_ambiguous_the_request_is_rejected() {
    let service = Service::given_database_is_unavailable();
    for cookie in [
        "justobox_session=short".to_string(),
        format!("justobox_session={0}; justobox_session={0}", "a".repeat(64)),
    ] {
        let request = format!("GET /account HTTP/1.1\r\nCookie: {cookie}\r\n\r\n");
        assert!(service
            .raw_request(request.as_bytes())
            .starts_with("HTTP/1.1 400"));
    }
}

#[test]
fn when_password_login_input_is_malformed_or_over_budget_it_is_rejected_before_verification() {
    let service = Service::given_database_is_unavailable();
    for body in [
        "{}",
        "[]",
        "{",
        r#"{"username":"one","password":""}"#,
        r#"{"username":"one","password":"pw","scope":"other"}"#,
    ] {
        let request = format!("POST /session HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len());
        assert!(service
            .raw_request(request.as_bytes())
            .starts_with("HTTP/1.1 400"));
    }
    let oversized = b"POST /session HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: 4097\r\n\r\n";
    assert!(service.raw_request(oversized).starts_with("HTTP/1.1 413"));
}

#[test]
fn when_bearer_and_browser_credentials_are_combined_the_scope_is_not_guessed() {
    let service = Service::given_database_is_unavailable();
    let request = format!(
        "GET /account HTTP/1.1\r\nAuthorization: Bearer {0}\r\nCookie: justobox_session={0}\r\n\r\n",
        "a".repeat(64)
    );
    assert!(service
        .raw_request(request.as_bytes())
        .starts_with("HTTP/1.1 400"));
}

#[test]
fn when_opening_first_run_setup_the_form_has_one_password_and_a_visibility_toggle() {
    let service = Service::given_database_is_unavailable();
    let response = service.request("GET", "/setup");
    assert!(response.starts_with("HTTP/1.1 200"));
    assert_eq!(response.matches("type=\"password\"").count(), 1);
    assert!(response.contains("Show password"));
    assert!(response.contains("Referrer-Policy: no-referrer"));
}

#[test]
fn when_opening_first_run_setup_dns_guidance_waits_for_a_mail_domain() {
    let service = Service::given_database_is_unavailable();
    let page = service.request("GET", "/setup");
    assert!(page.contains(r#"src="/assets/alpine.js""#));
    assert!(page.contains(r#"x-data="setup""#));
    assert!(page.contains(r#"x-on:submit.prevent="loadDns""#));
    assert!(page.contains(r#"x-text="records.mailHost""#));
    assert!(page.contains(r#"id="dns-setup" hidden"#));
    assert!(page.contains(r#"name="domain""#));
    for record in [
        "IPv4 (A)",
        "IPv6 (AAAA)",
        "MX",
        "SPF",
        "DKIM",
        "DMARC",
        "PTR",
    ] {
        assert!(page.contains(record), "{record}");
    }
}

#[test]
fn when_a_mail_domain_is_entered_dns_guidance_uses_its_record_names() {
    let service = Service::given_database_is_unavailable();
    let response = dns_guidance(&service, r#"{"domain":" News.Example.Test. "}"#);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let (_, body) = response.split_once("\r\n\r\n").unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(body).unwrap(),
        serde_json::json!({
            "domain": "news.example.test",
            "mailHost": "mail.news.example.test",
            "dkimOwner": "<selector>._domainkey.news.example.test",
            "dmarcOwner": "_dmarc.news.example.test"
        })
    );
}

#[test]
fn when_mail_domain_input_is_invalid_the_guide_rejects_it() {
    let service = Service::given_database_is_unavailable();
    for body in [
        r#"{"domain":"https://example.test"}"#,
        r#"{"domain":"admin@example.test"}"#,
        r#"{"domain":"192.0.2.1"}"#,
        r#"{"domain":"localhost"}"#,
        r#"{"domain":"example..test"}"#,
        r#"{"domain":"example.test","domain":"another.test"}"#,
        r#"["example.test"]"#,
    ] {
        assert!(
            dns_guidance(&service, body).starts_with("HTTP/1.1 400"),
            "{body}"
        );
    }
    let foreign = b"POST /setup/dns HTTP/1.1\r\nOrigin: http://foreign.test\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}";
    assert!(service.raw_request(foreign).starts_with("HTTP/1.1 403"));
}

fn dns_guidance(service: &Service, body: &str) -> String {
    let request = format!("POST /setup/dns HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    service.raw_request(request.as_bytes())
}

#[test]
fn when_setup_origin_is_foreign_registration_is_denied() {
    let service = Service::given_database_is_unavailable();
    let request = b"POST /setup HTTP/1.1\r\nOrigin: http://foreign.test\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}";
    assert!(service.raw_request(request).starts_with("HTTP/1.1 403"));
}

#[test]
fn when_setup_uses_a_remote_plain_http_origin_registration_is_denied() {
    let service = Service::given_origin("http://mail.example.test");
    let request = b"POST /setup HTTP/1.1\r\nOrigin: http://mail.example.test\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}";
    assert!(service.raw_request(request).starts_with("HTTP/1.1 403"));
}

#[test]
fn when_setup_has_unknown_or_duplicate_fields_it_is_rejected_before_database_access() {
    let service = Service::given_database_is_unavailable();
    let fields = format!(
        r#""token":"{}","email":"first@example.test","password":"a long enough password""#,
        "a".repeat(64)
    );
    for extra in [r#""admin":true"#, r#""email":"second@example.test""#] {
        let body = format!("{{{fields},{extra}}}");
        let request = format!("POST /setup HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        assert!(service
            .raw_request(request.as_bytes())
            .starts_with("HTTP/1.1 400"));
    }
}

#[test]
fn when_setup_is_a_positional_array_registration_is_rejected() {
    let service = Service::given_database_is_unavailable();
    let body = format!(
        r#"["{}","first@example.test","a long enough password"]"#,
        "a".repeat(64)
    );
    let request = format!("POST /setup HTTP/1.1\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
    assert!(service
        .raw_request(request.as_bytes())
        .starts_with("HTTP/1.1 400"));
}
