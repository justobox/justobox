mod submission_support;
use submission_support::Submission;

#[test]
fn trickling_tls_handshake_bytes_cannot_extend_the_handshake_deadline() {
    let service = Submission::start();
    assert!(service.trickled_handshake_closes());
}

#[test]
fn plaintext_clients_cannot_receive_an_smtp_greeting_or_authenticate() {
    let service = Submission::start();
    let reply = service.plaintext_reply();
    assert!(!reply.starts_with(b"220"));
    assert!(!reply.starts_with(b"235"));
    assert!(service.connect().command("QUIT").starts_with("221"));
}

#[test]
fn submission_requires_authentication_before_accepting_mail() {
    let service = Submission::start();
    let mut client = service.connect();
    assert!(client.command("EHLO localhost").contains("AUTH PLAIN"));
    assert!(client
        .command("MAIL FROM:<one@example.test>")
        .starts_with("530"));
    assert!(client.command("AUTH PLAIN !!!").starts_with("501"));
    assert!(client.command("QUIT").starts_with("221"));
}

#[test]
fn submission_fails_closed_when_authentication_storage_is_unavailable() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let service = Submission::start();
    let mut client = service.connect();
    client.command("EHLO localhost");
    let credentials = STANDARD.encode(format!("\0one@example.test\0{}", "a".repeat(64)));
    assert!(client
        .command(&format!("AUTH PLAIN {credentials}"))
        .starts_with("454"));
    assert!(client
        .command("MAIL FROM:<one@example.test>")
        .starts_with("530"));
}

#[test]
fn renewed_certificate_is_served_without_interrupting_existing_sessions() {
    let directory = RenewalDirectory::new();
    assert!(directory.install("cert.pem", "key.pem", "localhost"));
    let service = Submission::start_with(Some(&directory.0));
    let mut existing = service.connect();
    assert!(!existing.uses_renewed_certificate());
    assert!(directory.install("renewed-cert.pem", "renewed-key.pem", "localhost"));
    await_renewal(&service);
    assert!(existing.command("QUIT").starts_with("221"));
    drop(service);
    assert!(Submission::start_with(Some(&directory.0))
        .connect()
        .uses_renewed_certificate());
}

struct RenewalDirectory(std::path::PathBuf);

impl Drop for RenewalDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rejected_renewals_preserve_the_active_certificate_across_restart() {
    let directory = RenewalDirectory::new();
    assert!(directory.install("cert.pem", "key.pem", "localhost"));
    let service = Submission::start_with(Some(&directory.0));
    assert!(!directory.install("renewed-cert.pem", "key.pem", "localhost"));
    assert!(!directory.install("renewed-cert.pem", "renewed-key.pem", "wrong.example"));
    assert!(!service.connect().uses_renewed_certificate());
    drop(service);
    assert!(!Submission::start_with(Some(&directory.0))
        .connect()
        .uses_renewed_certificate());
}

#[test]
fn failed_publication_discards_the_unpublished_private_key() {
    let directory = RenewalDirectory::new();
    std::fs::create_dir(directory.0.join("active")).unwrap();
    assert!(!directory.install("cert.pem", "key.pem", "localhost"));
    let entries = std::fs::read_dir(&directory.0).unwrap().count();
    assert_eq!(entries, 2, "failed publication left unpublished files");
}

#[test]
fn damaged_generation_is_rejected_and_a_new_install_restores_renewal() {
    let directory = RenewalDirectory::new();
    assert!(directory.install("cert.pem", "key.pem", "localhost"));
    let service = Submission::start_with(Some(&directory.0));
    directory.publish_damaged_generation();
    directory.wait_for_rejection();
    assert!(!service.connect().uses_renewed_certificate());
    assert!(directory.install("renewed-cert.pem", "renewed-key.pem", "localhost"));
    await_renewal(&service);
}

impl RenewalDirectory {
    fn publish_damaged_generation(&self) {
        let name = "00000000000000000000000000000000";
        let path = self.0.join(name);
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("cert.pem"), vec![0; 65_537]).unwrap();
        std::fs::write(path.join("key.pem"), b"truncated key").unwrap();
        let pending = self.0.join("damaged");
        std::fs::write(&pending, name).unwrap();
        std::fs::rename(pending, self.0.join("active")).unwrap();
    }

    fn wait_for_rejection(&self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while !std::fs::read_to_string(self.0.join("listener.log"))
            .unwrap()
            .contains("certificate reload rejected")
        {
            assert!(
                std::time::Instant::now() < deadline,
                "listener did not reject the damaged generation"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    fn new() -> Self {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let directory =
            std::env::temp_dir().join(format!("justobox-renewal-{}", u64::from_ne_bytes(random)));
        std::fs::create_dir(&directory).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let roots = [
            &include_bytes!("submission_support/cert.pem")[..],
            &include_bytes!("submission_support/renewed-cert.pem")[..],
        ]
        .concat();
        std::fs::write(directory.join("roots.pem"), roots).unwrap();
        Self(directory)
    }

    fn install(&self, cert: &str, key: &str, hostname: &str) -> bool {
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/submission_support");
        std::process::Command::new(env!("CARGO_BIN_EXE_justobox-server"))
            .arg("certificate-install")
            .env("JUSTOBOX_TLS_GENERATIONS", &self.0)
            .env("JUSTOBOX_TLS_HOSTNAME", hostname)
            .env("JUSTOBOX_TLS_TRUST_FILE", self.0.join("roots.pem"))
            .env("JUSTOBOX_TLS_CERT_FILE", fixtures.join(cert))
            .env("JUSTOBOX_TLS_KEY_FILE", fixtures.join(key))
            .output()
            .unwrap()
            .status
            .success()
    }
}

fn await_renewal(service: &Submission) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while !service.connect().uses_renewed_certificate() {
        assert!(
            std::time::Instant::now() < deadline,
            "new TLS sessions still serve the startup certificate"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn operator_status_reports_the_running_generation_and_reload_recovery() {
    let directory = RenewalDirectory::new();
    assert!(directory.install("cert.pem", "key.pem", "localhost"));
    assert!(
        !directory.status().status.success(),
        "stopped listener appeared healthy"
    );
    let service = Submission::start_with(Some(&directory.0));
    let initial = directory.await_status("ready");
    assert!(initial["expires_at"].as_u64().unwrap() > initial["checked_at"].as_u64().unwrap());
    assert!(initial["last_successful_reload"].as_u64().is_some());
    directory.publish_damaged_generation();
    let rejected = directory.await_status("reload-rejected");
    assert_eq!(initial["generation"], rejected["generation"]);
    assert_eq!(
        initial["last_successful_reload"],
        rejected["last_successful_reload"]
    );
    assert!(directory.install("renewed-cert.pem", "renewed-key.pem", "localhost"));
    await_renewal(&service);
    let recovered = directory.await_status("ready");
    assert_ne!(initial["generation"], recovered["generation"]);
}

impl RenewalDirectory {
    fn status(&self) -> std::process::Output {
        std::process::Command::new(env!("CARGO_BIN_EXE_justobox-server"))
            .arg("certificate-status")
            .env("JUSTOBOX_TLS_GENERATIONS", &self.0)
            .output()
            .unwrap()
    }

    fn await_status(&self, expected: &str) -> serde_json::Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let output = self.status();
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output.stdout) {
                if value["state"] == expected {
                    assert_eq!(output.status.success(), expected == "ready");
                    return value;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "missing status: {expected}"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

#[test]
fn operator_status_alerts_on_expiry_and_stale_listener_observations() {
    let directory = RenewalDirectory::new();
    let now = rustls::pki_types::UnixTime::now().as_secs();
    for (expiry, checked, expected) in [
        (now + 86400, now, "expiring"),
        (now - 1, now, "expired"),
        (now + 86400 * 90, now - 60, "stale"),
        (now + 86400 * 90, now + 60, "stale"),
    ] {
        directory.write_status(expiry, checked, serde_json::Value::Null);
        let output = directory.status();
        assert!(!output.status.success());
        let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["state"], expected);
        assert!(value.get("private_key").is_none());
    }
}

#[test]
fn invalid_or_oversized_operator_status_cannot_disclose_untrusted_details() {
    let directory = RenewalDirectory::new();
    directory.write_status(1, 1, serde_json::json!("SECRET /private/key/path"));
    let output = directory.status();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("SECRET"));
    std::fs::write(directory.0.join("status.json"), vec![b'x'; 1025]).unwrap();
    let output = directory.status();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn ambiguous_or_malformed_status_fields_cannot_be_reported_as_ready() {
    let directory = RenewalDirectory::new();
    for field in [r#""tls_valid":false"#, r#""future":1e999"#] {
        directory.write_ready_status_with_extra_field(field);
        let output = directory.status();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
}

impl RenewalDirectory {
    fn write_ready_status_with_extra_field(&self, field: &str) {
        let now = rustls::pki_types::UnixTime::now().as_secs();
        self.write_status(now + 86400 * 90, now, serde_json::Value::Null);
        let path = self.0.join("status.json");
        let snapshot = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{{{field},{}", &snapshot[1..])).unwrap();
    }

    fn write_status(&self, expiry: u64, checked: u64, error: serde_json::Value) {
        let value = serde_json::json!({
            "generation": "00000000000000000000000000000000",
            "expires_at": expiry,
            "checked_at": checked,
            "last_successful_reload": checked,
            "reload_error": error,
            "tls_valid": true,
            "private_key": "SECRET"
        });
        std::fs::write(self.0.join("status.json"), value.to_string()).unwrap();
    }
}
