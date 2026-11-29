use std::process::{Command, Output};
mod dns_support;

fn check() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_justobox-server"));
    command
        .arg("dkim-check")
        .env("JUSTOBOX_OUTBOUND_SENDER", "one@example.test")
        .env("JUSTOBOX_DKIM_SELECTOR", "nov2026")
        .env(
            "JUSTOBOX_DKIM_KEY_FILE",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/submission_support/key.pem"
            ),
        )
        .env_remove("JUSTOBOX_DB_PASSWORD_FILE");
    command
}

fn published_key() -> String {
    include_str!("dkim_support/public.pem")
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect()
}

fn lookup(records: Vec<String>, code: u8) -> Output {
    let dns = dns_support::Server::start(records, code);
    query(&dns)
}

fn query(dns: &dns_support::Server) -> Output {
    check()
        .env("JUSTOBOX_DNS_SERVER", dns.address().to_string())
        .output()
        .unwrap()
}

#[test]
fn cname_publication_validates_the_key_returned_for_its_target() {
    let dns = dns_support::Server::alias(format!("v=DKIM1; p={}", published_key()));
    let output = query(&dns);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn two_connected_aliases_validate_the_terminal_publication() {
    let dns = dns_support::Server::two_hops(format!("v=DKIM1; p={}", published_key()));
    let output = query(&dns);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn conflicting_aliases_fail_even_when_one_target_has_a_matching_key() {
    let dns = dns_support::Server::conflicting_aliases(format!("v=DKIM1; p={}", published_key()));
    denied(query(&dns), "Invalid DKIM DNS alias chain");
}

#[test]
fn txt_coexisting_with_an_alias_cannot_validate_a_matching_key() {
    let dns = dns_support::Server::alias_with_txt(format!("v=DKIM1; p={}", published_key()));
    denied(query(&dns), "Invalid DKIM DNS alias chain");
}

#[test]
fn unrelated_matching_key_cannot_validate_a_revoked_queried_key() {
    let dns = dns_support::Server::unrelated(
        format!("v=DKIM1; p={}", published_key()),
        "v=DKIM1; p=".into(),
        true,
    );
    assert!(
        !query(&dns).status.success(),
        "unrelated owner must never validate publication"
    );
}

#[test]
fn matching_key_in_another_dns_class_cannot_validate_a_revoked_internet_key() {
    let dns = dns_support::Server::wrong_class(format!("v=DKIM1; p={}", published_key()));
    denied(query(&dns), "DKIM:");
}

#[test]
fn unrelated_txt_does_not_make_a_matching_publication_ambiguous() {
    let dns = dns_support::Server::unrelated(
        "v=DKIM1; p=".into(),
        format!("v=DKIM1; p={}", published_key()),
        false,
    );
    let output = query(&dns);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn malformed_dns_and_unresponsive_resolver_fail_without_hanging() {
    denied(
        query(&dns_support::Server::malformed()),
        "DNS lookup failed",
    );
    let dns = dns_support::Server::unresponsive();
    let started = std::time::Instant::now();
    denied(query(&dns), "DNS lookup failed");
    assert!(started.elapsed() < std::time::Duration::from_secs(6));
}

fn denied(output: Output, reason: &str) {
    assert!(!output.status.success(), "must reject invalid publication");
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(reason),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn published_split_txt_key_matches_without_database_or_relay_credentials() {
    let output = lookup(vec![format!("v=DKIM1; k=rsa; p={}", published_key())], 0);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("nov2026._domainkey.example.test."));
    assert!(text.contains("matches"));
    assert!(!text.contains("PRIVATE"));
}

#[test]
fn missing_and_ambiguous_publications_offer_distinct_recovery_guidance() {
    denied(lookup(vec![], 3), "No DKIM TXT record");
    denied(lookup(vec![], 0), "No DKIM TXT record");
    let record = format!("v=DKIM1; p={}", published_key());
    denied(
        lookup(vec![record.clone(), record], 0),
        "Multiple TXT records",
    );
}

#[test]
fn wrong_revoked_and_restricted_keys_never_report_success() {
    for record in [
        "v=DKIM1; p=".to_string(),
        "v=DKIM1; p=not-base64".to_string(),
        format!("v=DKIM1; p={}; p={}", published_key(), published_key()),
        format!("v=DKIM1; k=ed25519; p={}", published_key()),
        format!("v=DKIM1; h=sha1; p={}", published_key()),
        format!("v=DKIM1; s=other; p={}", published_key()),
        format!("v=DKIM1; t=y; p={}", published_key()),
    ] {
        denied(
            lookup(vec![record], 0),
            "DKIM TXT record is invalid or restricted",
        );
    }
    denied(
        lookup(vec!["v=DKIM1; p=YW5vdGhlci1rZXk=".into()], 0),
        "Published DKIM key does not match",
    );
}

#[test]
fn optional_tags_and_whitespace_preserve_a_matching_email_key() {
    let key = published_key();
    let spaced = format!("{} \t{}", &key[..100], &key[100..]);
    let output = lookup(
        vec![format!(
            "p={spaced}; h=sha256:sha1:future-hash; s=email:future-service; t=s:future-flag; n=operator note"
        )],
        0,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn malformed_tag_lists_and_control_characters_do_not_validate_a_matching_key() {
    for record in [
        format!("v=DKIM1; p={};;", published_key()),
        format!("p={}; v=DKIM1", published_key()),
        format!("v=DKIM2; p={}", published_key()),
        format!(
            "v=DKIM1; p={}; n=untrusted\nprivate-dns-data",
            published_key()
        ),
    ] {
        let output = lookup(vec![record], 0);
        assert!(!String::from_utf8_lossy(&output.stderr).contains("private-dns-data"));
        denied(output, "DKIM TXT record is invalid or restricted");
    }
}

#[test]
fn malformed_hash_service_and_flag_lists_cannot_validate_a_matching_key() {
    for restriction in [
        "h=sha256:",
        "h=:sha256",
        "h=sha256:bad/token",
        "s=email:",
        "s=email::other",
        "t=s:",
    ] {
        denied(
            lookup(
                vec![format!("v=DKIM1; p={}; {restriction}", published_key())],
                0,
            ),
            "DKIM TXT record is invalid or restricted",
        );
    }
}

#[test]
fn oversized_record_and_excessive_record_count_fail_with_bounded_response_guidance() {
    for records in [vec!["x".repeat(4097)], vec!["x".into(); 17]] {
        denied(lookup(records, 0), "DNS response exceeds limits");
    }
}

#[test]
fn dns_failures_and_invalid_operator_configuration_do_not_leak_inputs() {
    denied(lookup(vec![], 2), "DNS lookup failed");
    for (name, value) in [
        ("JUSTOBOX_DNS_SERVER", "private-infrastructure-name"),
        ("JUSTOBOX_DKIM_KEY_FILE", "private-key-path"),
        ("JUSTOBOX_DKIM_SELECTOR", "injected\nselector"),
    ] {
        let output = check().env(name, value).output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!String::from_utf8_lossy(&output.stderr).contains(value));
    }
    denied(
        check().env_remove("JUSTOBOX_DNS_SERVER").output().unwrap(),
        "JUSTOBOX_DNS_SERVER",
    );
}

#[test]
fn mx_check_lists_exchangers_in_delivery_preference_order() {
    let dns = dns_support::Server::mx(vec![
        (20, b"\x06backup\x04test\0"),
        (10, b"\x07primary\x04test\0"),
    ]);
    let output = mx_check(&dns);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "10 primary.test.\n20 backup.test.\n"
    );
}

#[test]
fn mx_check_reports_that_a_null_exchange_refuses_mail() {
    let dns = dns_support::Server::mx(vec![(0, b"\0")]);
    denied(mx_check(&dns), "Domain does not accept email");
}

fn mx_check(dns: &dns_support::Server) -> Output {
    Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .args(["mx-check", "recipient.test"])
        .env("JUSTOBOX_DNS_SERVER", dns.address().to_string())
        .output()
        .unwrap()
}

#[test]
fn mx_check_reports_a_root_exchange_with_other_records_as_malformed() {
    let dns = dns_support::Server::mx(vec![(0, b"\0"), (10, b"\x07primary\x04test\0")]);
    denied(mx_check(&dns), "Malformed MX records");
}

#[test]
fn one_shot_reaches_dns_without_a_database_and_reports_null_mx() {
    let dns = dns_support::Server::mx(vec![(0, b"\0")]);
    let output = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .args(["send-direct", "person@recipient.test", "Test", "hello"])
        .env("JUSTOBOX_OUTBOUND_SENDER", "sender@example.test")
        .env("JUSTOBOX_DIRECT_HOSTNAME", "mail.example.test")
        .env("JUSTOBOX_DNS_SERVER", dns.address().to_string())
        .env(
            "JUSTOBOX_DIRECT_CA_FILE",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/submission_support/cert.pem"
            ),
        )
        .env_remove("JUSTOBOX_DB_PASSWORD_FILE")
        .env_remove("JUSTOBOX_DKIM_SELECTOR")
        .env_remove("JUSTOBOX_DKIM_KEY_FILE")
        .output()
        .unwrap();
    denied(output, "publishes a null MX");
}
