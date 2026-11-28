use serde_json::Value;
use std::{path::Path, process::Command};

fn model(options: &[&str], settings: &[(&str, &str)]) -> Value {
    model_with_files(&["--file", "compose.yaml"], options, settings)
}

fn model_with_files(files: &[&str], options: &[&str], settings: &[(&str, &str)]) -> Value {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut compose = Command::new("docker");
    for (name, _) in std::env::vars_os() {
        let key = name.to_string_lossy();
        if key.starts_with("JUSTOBOX_") || key.starts_with("COMPOSE_") {
            compose.env_remove(name);
        }
    }
    let output = compose
        .current_dir(root)
        .env("COMPOSE_DISABLE_ENV_FILE", "1")
        .arg("compose")
        .args(files)
        .args(options)
        .args(["config", "--format", "json"])
        .envs(settings.iter().copied())
        .output()
        .unwrap();
    assert!(output.status.success(), "Compose could not load the stack");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
#[ignore = "requires the Docker Compose CLI"]
fn local_object_storage_uses_a_private_network_and_persistent_data() {
    let stack = model_with_files(
        &["--file", "compose.yaml", "--file", "compose.storage.yaml"],
        &[],
        &[
            ("JUSTOBOX_RUSTFS_IMAGE", "example.test/rustfs:fixture"),
            ("JUSTOBOX_RUSTFS_ACCESS_KEY", "fixture-admin-access-key"),
            ("JUSTOBOX_RUSTFS_SECRET_KEY", "fixture-admin-secret-key"),
            ("JUSTOBOX_S3_ACCESS_KEY", "fixture-access-key"),
            ("JUSTOBOX_S3_SECRET_KEY", "fixture-secret-key"),
        ],
    );
    let services = &stack["services"];
    assert_eq!(
        services["app"]["environment"]["JUSTOBOX_S3_ENDPOINT"],
        "http://rustfs:9000"
    );
    assert!(services["app"]["networks"].get("object-storage").is_some());
    assert_eq!(
        services["app"]["environment"]["JUSTOBOX_S3_ACCESS_KEY"],
        "fixture-access-key"
    );
    assert!(services["smtp"]["networks"].get("object-storage").is_none());
    assert_eq!(services["rustfs"]["ports"][0]["host_ip"], "127.0.0.1");
    assert_eq!(services["rustfs"]["volumes"][0]["source"], "object-data");
}

#[test]
#[ignore = "requires the Docker Compose CLI"]
fn default_stack_only_selects_foundation_services() {
    let stack = model(&[], &[]);
    let services = stack["services"].as_object().unwrap();
    assert_eq!(services.len(), 5);
    assert!(services["app"].get("ports").is_none());
    assert_eq!(services["nginx"]["ports"][0]["host_ip"], "127.0.0.1");
    assert!(services["db"].get("ports").is_none());
    for name in ["app", "db", "migrate", "smtp", "nginx"] {
        assert!(services.contains_key(name), "missing {name}");
    }
}

#[test]
#[ignore = "requires the Docker Compose CLI"]
fn optional_profiles_only_select_the_requested_mail_service() {
    for service in ["submission", "outbound", "outbound-dkim"] {
        let stack = model(&["--profile", service], &[]);
        let services = stack["services"].as_object().unwrap();
        assert_eq!(services.len(), 6);
        let selected = services
            .get(service)
            .unwrap_or_else(|| panic!("missing {service}"));
        let secrets = selected["secrets"].as_array().unwrap();
        assert_eq!(
            secrets.iter().any(|secret| secret["source"] == "dkim-key"),
            service == "outbound-dkim"
        );
        if service == "submission" {
            assert_eq!(selected["ports"][0]["host_ip"], "127.0.0.1");
        }
    }
}

#[test]
#[ignore = "requires the Docker Compose CLI"]
fn outbound_profile_refuses_to_ignore_dkim_settings() {
    for settings in [
        &[("JUSTOBOX_DKIM_SELECTOR", "expected-signature")][..],
        &[("JUSTOBOX_DKIM_KEY_FILE", "./private/expected-key")],
        &[
            ("JUSTOBOX_DKIM_SELECTOR", "expected-signature"),
            ("JUSTOBOX_DKIM_KEY_FILE", "./private/expected-key"),
        ],
    ] {
        let stack = model(&["--profile", "outbound"], settings);
        let environment = &stack["services"]["outbound"]["environment"];
        for (key, value) in settings {
            let expected = if *key == "JUSTOBOX_DKIM_KEY_FILE" {
                "/run/secrets/dkim-key"
            } else {
                value
            };
            assert_eq!(environment[key], expected);
        }
    }
}

#[test]
#[ignore = "requires the Docker Compose CLI"]
fn test_override_adds_storage_checks_and_the_fixture_mount() {
    let stack = model(
        &["--file", "compose.test.yaml", "--profile", "test"],
        &[("JUSTOBOX_TEST_INIT_SCRIPT", "./fixture.sh")],
    );
    let services = stack["services"].as_object().unwrap();
    assert!(services.contains_key("mailbox-tests"));
    assert!(services["db"]["volumes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|volume| { volume["target"] == "/docker-entrypoint-initdb.d/999_test_delay.sh" }));
}

#[test]
#[ignore = "requires the Docker Compose CLI"]
fn migration_and_app_share_the_operator_origin_and_leave_the_default_to_rust() {
    let default = model(&[], &[]);
    let custom = model(
        &[],
        &[("JUSTOBOX_BROWSER_ORIGIN", "https://mail.example.test")],
    );
    for service in ["migrate", "app"] {
        assert_eq!(
            default["services"][service]["environment"]["JUSTOBOX_BROWSER_ORIGIN"],
            ""
        );
        assert_eq!(
            custom["services"][service]["environment"]["JUSTOBOX_BROWSER_ORIGIN"],
            "https://mail.example.test"
        );
    }
}
