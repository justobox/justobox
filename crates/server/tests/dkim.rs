use base64::{engine::general_purpose::STANDARD, Engine};
use justobox_server::smtp::relay::dkim::Signer;
use std::process::Command;
mod dkim_support;

fn signer() -> Signer {
    Signer::load(
        "one@example.test",
        "nov2026",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/submission_support/key.pem"
        ),
    )
    .unwrap()
}

#[test]
fn signed_mail_preserves_original_bytes_and_authenticates_headers_and_complete_body() {
    let raw = b"From: one@example.test\r\nSubject:  outbound\t message \r\nTo: remote@provider.test\r\n\r\n.hello\r\n\r\n";
    let signed = signer().sign(raw).expect("configured mail must be signed");
    assert!(signed.ends_with(raw));
    assert!(signed.starts_with(b"DKIM-Signature: v=1; a=rsa-sha256; c=relaxed/simple;\r\n"));
    assert!(signed.split(|b| *b == b'\n').all(|line| line.len() <= 998));
    assert!(dkim_support::verifies(&signed, &signer().dns_record()));
    let changed = String::from_utf8(signed.clone())
        .unwrap()
        .replace(".hello", ".changed");
    assert!(!dkim_support::verifies(
        changed.as_bytes(),
        &signer().dns_record()
    ));
    let extra = String::from_utf8(signed).unwrap().replace(
        "Subject:  outbound",
        "Subject: injected\r\nSubject:  outbound",
    );
    assert!(!dkim_support::verifies(
        extra.as_bytes(),
        &signer().dns_record()
    ));
}

#[test]
fn folded_subject_is_signed_without_changing_the_message_bytes() {
    let raw = b"From: one@example.test\r\nSubject: =?UTF-8?B?aGVsbG8=?=\r\n =?UTF-8?B?IHdvcmxk?=\r\n\r\nbody\r\n";
    let signed = signer().sign(raw).expect("a folded Subject can be signed");
    assert!(signed.ends_with(raw));
    assert!(dkim_support::verifies(&signed, &signer().dns_record()));
}

#[test]
fn forged_from_and_invalid_mime_cannot_obtain_a_signature() {
    for raw in [
        &b"From:\r\n one@example.test\r\n\r\nbody\r\n"[..],
        &b"From: other@example.test\r\n\r\nbody\r\n"[..],
        &b"From: one@example.test\r\nFrom: one@example.test\r\n\r\nbody\r\n"[..],
        &b"From: one@example.test\r\nBcc: secret@provider.test\r\n\r\nbody\r\n"[..],
        &b"From: one@example.test\n\nbody\n"[..],
    ] {
        assert!(signer().sign(raw).is_err());
    }
}

fn record() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_justobox-server"));
    command
        .arg("dkim-record")
        .env("JUSTOBOX_OUTBOUND_SENDER", "one@example.test")
        .env("JUSTOBOX_DKIM_SELECTOR", "nov2026")
        .env(
            "JUSTOBOX_DKIM_KEY_FILE",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/submission_support/key.pem"
            ),
        );
    command
}

#[test]
fn configured_signing_key_produces_a_publishable_public_dns_record_without_database_access() {
    let output = record()
        .env_remove("JUSTOBOX_DB_PASSWORD_FILE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "DKIM DNS record command must succeed"
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.starts_with("nov2026._domainkey.example.test. IN TXT (\n"));
    assert!(text.contains("v=DKIM1; k=rsa; p="));
    assert!(!text.contains("PRIVATE"));
    let value = text
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
        })
        .collect::<String>();
    let expected = include_str!("dkim_support/public.pem")
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect::<String>();
    assert_eq!(
        STANDARD.decode(value.split_once("p=").unwrap().1).unwrap(),
        STANDARD.decode(expected).unwrap(),
        "DNS public key must match an independent OpenSSL SPKI export"
    );
    assert!(text
        .lines()
        .skip(1)
        .all(|line| line == ")" || line.len() <= 244));
}

#[test]
fn invalid_selector_or_sender_never_produces_a_dns_record() {
    for (name, value) in [
        ("JUSTOBOX_DKIM_SELECTOR", "bad; p=injected"),
        ("JUSTOBOX_DKIM_SELECTOR", "bad..selector"),
        ("JUSTOBOX_DKIM_SELECTOR", ""),
        (
            "JUSTOBOX_OUTBOUND_SENDER",
            "one@example.test\r\nInjected: yes",
        ),
        ("JUSTOBOX_DKIM_KEY_FILE", "does-not-exist"),
    ] {
        let output = record().env(name, value).output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(value.is_empty() || !String::from_utf8_lossy(&output.stderr).contains(value));
    }
}

#[test]
fn malformed_and_oversized_key_files_fail_without_a_record_or_secret_diagnostics() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("justobox-dkim-{}-{unique}.pem", std::process::id()));
    for bytes in [b"invalid-private-test-material".to_vec(), vec![b' '; 16385]] {
        std::fs::write(&path, &bytes).unwrap();
        let output = record()
            .env("JUSTOBOX_DKIM_KEY_FILE", &path)
            .output()
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&output.stderr).contains("invalid-private-test-material"));
    }
}

#[test]
fn empty_bodies_and_repeated_headers_verify_but_appended_content_and_new_from_do_not() {
    for raw in [
        "From: one@example.test\r\nSubject: empty\r\n\r\n",
        "From: one@example.test\r\nX-Test: first\r\nX-Test: second\r\n\r\nbody \t\r\n\r\n",
    ] {
        let signed = signer().sign(raw.as_bytes()).unwrap();
        let record = signer().dns_record();
        assert!(dkim_support::verifies(&signed, &record));
        let mut appended = signed.clone();
        appended.extend_from_slice(b"added\r\n");
        assert!(!dkim_support::verifies(&appended, &record));
        let injected = String::from_utf8(signed)
            .unwrap()
            .replace("From: one@", "From: forged@example.test\r\nFrom: one@");
        assert!(!dkim_support::verifies(injected.as_bytes(), &record));
    }
}

#[test]
fn rotating_to_a_new_key_and_selector_verifies_only_against_the_new_dns_record() {
    let next = Signer::load(
        "one@example.test",
        "next2026",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/dkim_support/rotation-key.pem"
        ),
    )
    .unwrap();
    let signed = next
        .sign(b"From: one@example.test\r\n\r\nbody\r\n")
        .unwrap();
    assert!(String::from_utf8_lossy(&signed).contains("s=next2026;"));
    assert!(dkim_support::verifies(&signed, &next.dns_record()));
    assert!(!dkim_support::verifies(&signed, &signer().dns_record()));
    assert!(Signer::load(
        "one@example.test",
        "weak",
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/dkim_support/weak-key.pem"
        )
    )
    .is_err());
}

#[test]
fn excessive_header_counts_and_names_are_refused_before_signing() {
    for raw in [
        format!(
            "From: one@example.test\r\n{}\r\nbody\r\n",
            "X-Test: value\r\n".repeat(128)
        ),
        format!(
            "From: one@example.test\r\n{}: value\r\n\r\nbody\r\n",
            "X".repeat(65)
        ),
    ] {
        assert!(signer().sign(raw.as_bytes()).is_err());
    }
}
