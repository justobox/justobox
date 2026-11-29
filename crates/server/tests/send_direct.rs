use std::process::{Command, Stdio};

#[test]
fn one_shot_rejects_header_injection_before_attempting_delivery() {
    let output = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .args([
            "send-direct",
            "recipient@example.test",
            "first\r\nBcc: hidden@example.test",
            "hello",
        ])
        .env("JUSTOBOX_OUTBOUND_SENDER", "sender@example.test")
        .env_remove("JUSTOBOX_DB_PASSWORD_FILE")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Check the recipient, subject, and body")
    );
}

#[test]
fn one_shot_reports_missing_direct_settings_without_a_database() {
    let output = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .args(["send-direct", "recipient@example.test", "Test", "hello"])
        .env("JUSTOBOX_OUTBOUND_SENDER", "sender@example.test")
        .env_remove("JUSTOBOX_DIRECT_HOSTNAME")
        .env_remove("JUSTOBOX_DB_PASSWORD_FILE")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("JUSTOBOX_DIRECT_HOSTNAME"));
}
