//! Shared first-run setup helpers for deployment cases.
use super::{password, wire, HttpResponse, Stack};
use serde_json::json;

pub fn reissue_link(stack: &Stack) -> String {
    let output = stack.compose(&["run", "--rm", "--no-deps", "migrate", "setup-link"]);
    setup_token(&output, stack.browser_origin())
}

pub fn setup_token(log: &str, origin: &str) -> String {
    let prefix = format!("{origin}/setup#");
    let token = log
        .lines()
        .find_map(|line| line.split_once(&prefix))
        .map(|(_, token)| token)
        .expect("the migration command announces the setup link");
    assert_eq!(token.len(), 64);
    token.into()
}

pub fn register_account(stack: &Stack, email: &str, token: &str) -> HttpResponse {
    register_with_password(stack, email, token, password())
}

pub fn register_with_password(
    stack: &Stack,
    email: &str,
    token: &str,
    password: &str,
) -> HttpResponse {
    let body = json!({"token": token, "email": email, "password": password});
    let request = format!(
        "POST /setup HTTP/1.1\r\nOrigin: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        stack.browser_origin(),
        body.to_string().len()
    );
    wire(stack, request.as_bytes())
}
