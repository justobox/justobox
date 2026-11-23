#[path = "http_cases/browser.rs"]
mod browser;
mod support;

use support::Service;

#[test]
fn when_database_is_down_liveness_still_succeeds() {
    let service = Service::given_database_is_unavailable();
    assert!(service.request("GET", "/live").starts_with("HTTP/1.1 200"));
}

#[test]
fn when_database_is_down_readiness_reports_unavailable_without_credentials() {
    let service = Service::given_database_is_unavailable();
    let response = service.request("GET", "/ready");
    assert!(response.starts_with("HTTP/1.1 503"));
    assert!(response.ends_with("unavailable\n"));
    assert!(!response.contains("password"));
}

#[test]
fn when_route_or_method_is_unsupported_the_request_is_rejected() {
    let service = Service::given_database_is_unavailable();
    assert!(service
        .request("GET", "/unknown")
        .starts_with("HTTP/1.1 404"));
    assert!(service
        .request("POST", "/ready")
        .starts_with("HTTP/1.1 405"));
}

#[test]
fn when_request_line_is_malformed_or_oversized_it_is_rejected() {
    let service = Service::given_database_is_unavailable();
    assert!(service
        .raw_request(b"GET /live HTTP/1.1 extra\r\n\r\n")
        .starts_with("HTTP/1.1 400"));
    let oversized = format!("GET /{} HTTP/1.1\r\n\r\n", "x".repeat(1100));
    assert!(service
        .raw_request(oversized.as_bytes())
        .starts_with("HTTP/1.1 400"));
}

#[test]
fn when_request_arrives_in_fragments_it_is_accepted() {
    let service = Service::given_database_is_unavailable();
    assert!(service
        .fragmented_liveness_request()
        .starts_with("HTTP/1.1 200"));
}

#[test]
fn when_headers_exceed_the_budget_the_request_is_rejected() {
    let service = Service::given_database_is_unavailable();
    assert!(service
        .oversized_header_request()
        .starts_with("HTTP/1.1 400"));
}

#[test]
fn when_client_stops_sending_the_request_times_out() {
    let service = Service::given_database_is_unavailable();
    assert!(service.raw_request(b"G").starts_with("HTTP/1.1 400"));
    assert!(service.request("GET", "/live").starts_with("HTTP/1.1 200"));
}

#[test]
fn when_account_credentials_are_missing_or_malformed_access_is_denied_without_database() {
    let service = Service::given_database_is_unavailable();
    for header in [
        "",
        "Authorization: Basic abc\r\n",
        "Authorization: Bearer short\r\n",
        "Authorization: Bearer AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\r\n",
        "Authorization: Bearer aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa extra\r\n",
    ] {
        let request = format!("GET /account HTTP/1.1\r\n{header}\r\n");
        let response = service.raw_request(request.as_bytes());
        assert!(response.starts_with("HTTP/1.1 401"), "{response}");
        assert!(response.contains("WWW-Authenticate: Bearer\r\n"));
        assert!(response.contains("Cache-Control: no-store\r\n"));
    }
}

#[test]
fn when_validly_shaped_credentials_cannot_be_verified_access_fails_closed() {
    let service = Service::given_database_is_unavailable();
    let request = format!(
        "GET /account HTTP/1.1\r\nAuthorization: Bearer {}\r\n\r\n",
        "a".repeat(64)
    );
    let response = service.raw_request(request.as_bytes());
    assert!(response.starts_with("HTTP/1.1 503"), "{response}");
    assert!(response.ends_with("unavailable\n"));
}

#[test]
fn when_header_and_bearer_scheme_use_mixed_case_the_credential_is_still_verified() {
    let service = Service::given_database_is_unavailable();
    let request = format!(
        "GET /account HTTP/1.1\r\naUtHoRiZaTiOn: bEaReR {}\r\n\r\n",
        "a".repeat(64)
    );
    assert!(service
        .raw_request(request.as_bytes())
        .starts_with("HTTP/1.1 503"));
}

#[test]
fn when_authorization_or_request_framing_is_ambiguous_the_request_is_rejected() {
    let service = Service::given_database_is_unavailable();
    for headers in [
        "Authorization: Bearer a\r\nauthorization: Bearer b\r\n",
        " Authorization: Bearer a\r\n",
        "Authorization : Bearer a\r\n",
        "Authorization: Bearer a\0\r\n",
        "Transfer-Encoding: chunked\r\n",
        "Content-Length: 1\r\n",
    ] {
        let request = format!("GET /account HTTP/1.1\r\n{headers}\r\n");
        assert!(service
            .raw_request(request.as_bytes())
            .starts_with("HTTP/1.1 400"));
    }
}
