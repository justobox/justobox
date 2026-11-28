use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const DB_SECRET: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/submission_support/db-password.txt"
);

#[test]
fn http_rejects_invalid_settings_before_listening_without_echoing_values() {
    for (setting, value) in [
        ("JUSTOBOX_DB_PORT", "private-invalid-setting"),
        ("JUSTOBOX_DB_PORT", "0"),
        ("JUSTOBOX_BROWSER_ORIGIN", "private-invalid-setting"),
        (
            "JUSTOBOX_BROWSER_ORIGIN",
            "https://example.test:private-invalid-setting",
        ),
        ("JUSTOBOX_BROWSER_ORIGIN", "http://:80"),
        ("JUSTOBOX_BROWSER_ORIGIN", "http://[::1]x:80"),
        (
            "JUSTOBOX_BROWSER_ORIGIN",
            "http://literal[private-invalid-setting]",
        ),
        (
            "JUSTOBOX_BROWSER_ORIGIN",
            "http://[private-invalid-setting]",
        ),
    ] {
        let mut server = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
            .env("JUSTOBOX_DB_PASSWORD_FILE", DB_SECRET)
            .env("JUSTOBOX_DB_PORT", "5432")
            .env("JUSTOBOX_BROWSER_ORIGIN", "http://127.0.0.1:8080")
            .env("JUSTOBOX_BIND", "127.0.0.1:0")
            .env(setting, value)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        assert_rejected_at_startup(&mut server, setting);
    }
}

#[test]
fn outbound_worker_refuses_an_empty_relay_address_at_startup() {
    let mut worker = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .arg("outbound")
        .env("JUSTOBOX_OUTBOUND_SENDER", "worker@example.test")
        .env("JUSTOBOX_OUTBOUND_TOKEN_FILE", DB_SECRET)
        .env("JUSTOBOX_RELAY_ADDRESS", "")
        .env("JUSTOBOX_RELAY_NAME", "localhost")
        .env(
            "JUSTOBOX_RELAY_CA_FILE",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/submission_support/cert.pem"
            ),
        )
        .env_remove("JUSTOBOX_RELAY_USERNAME")
        .env_remove("JUSTOBOX_RELAY_PASSWORD_FILE")
        .env_remove("JUSTOBOX_DKIM_SELECTOR")
        .env_remove("JUSTOBOX_DKIM_KEY_FILE")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    assert_rejected_at_startup(&mut worker, "JUSTOBOX_RELAY_ADDRESS");
}

fn assert_rejected_at_startup(process: &mut std::process::Child, setting: &str) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while process.try_wait().unwrap().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let status = process.try_wait().unwrap();
    if status.is_none() {
        process.kill().unwrap();
    }
    process.wait().unwrap();
    use std::io::Read;
    let mut stderr = String::new();
    process
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();
    assert!(
        status.is_some_and(|exit| !exit.success()),
        "process started with an invalid {setting}"
    );
    assert!(!stderr.contains("private-invalid-setting"));
}

#[test]
fn missing_database_password_file_keeps_migration_from_running() {
    let output = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .arg("migrate")
        .env_remove("JUSTOBOX_DB_PASSWORD_FILE")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}
