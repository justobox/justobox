use crate::fixture::{register_account, reissue_link, Stack};
use std::time::{Duration, Instant};

const EMAIL: &str = "startup@example.test";

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_the_app_starts_and_restarts_it_announces_the_listener_and_first_run_status() {
    let mut stack = Stack::start();
    assert_startup(&app_logs(&stack), true);
    stack.enable_browser();
    let token = reissue_link(&stack);
    assert_eq!(register_account(&stack, EMAIL, &token).status, 200);
    stack.replace("app");
    assert_startup(&app_logs(&stack), false);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_an_operator_provisioned_account_exists_the_pending_hint_is_withheld() {
    let stack = Stack::start();
    stack.sql(
        "INSERT INTO justobox.accounts (tenant_id, account_id, address)
         VALUES (1, 1, 'legacy@example.test')",
    );
    stack.replace("app");
    assert_startup(&app_logs(&stack), false);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_the_origin_cannot_host_setup_the_pending_hint_is_withheld() {
    let mut stack = Stack::start();
    stack.configure_origin("http://192.0.2.1:8080");
    stack.replace("app");
    assert_startup(&app_logs(&stack), false);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_the_database_is_offline_at_startup_the_listener_is_still_announced() {
    let stack = Stack::start();
    stack.compose(&["stop", "db"]);
    stack.compose(&["up", "--detach", "--force-recreate", "--no-deps", "app"]);
    assert_startup(&await_listener(&stack), false);
    stack.compose(&["start", "db"]);
    stack.wait_ready(200);
}

#[test]
#[ignore = "owns an isolated disposable Compose project"]
fn when_the_web_folder_is_missing_startup_names_the_export_command_and_exits() {
    let stack = Stack::start();
    let started = stack.compose_exit(&[
        "run",
        "--no-deps",
        "-e",
        "JUSTOBOX_WEB_DIR=/absent-web",
        "app",
    ]);
    assert!(
        !started,
        "the app must refuse to start when the web folder is missing"
    );
    let logs = app_logs(&stack);
    assert!(
        logs.contains("node scripts/export-web.mjs"),
        "startup must name the export command for recovery: {logs}"
    );
    assert!(
        logs.contains("/absent-web"),
        "startup must name the configured folder for recovery: {logs}"
    );
}

fn assert_startup(logs: &str, pending_setup: bool) {
    assert!(
        logs.contains("justobox-http listening on"),
        "app startup logs lack the listener announcement: {logs}"
    );
    if pending_setup {
        assert!(
            logs.contains("First-run setup pending"),
            "app startup logs lack the first-run hint: {logs}"
        );
    } else {
        assert!(
            !logs.contains("First-run setup pending"),
            "app startup logs show an unexpected first-run hint: {logs}"
        );
    }
}

fn app_logs(stack: &Stack) -> String {
    stack.compose(&["logs", "--no-log-prefix", "app"])
}

fn await_listener(stack: &Stack) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let logs = app_logs(stack);
        if logs.contains("justobox-http listening on") {
            return logs;
        }
        assert!(
            Instant::now() < deadline,
            "app did not announce its listener: {logs}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}
