use justobox_server::smtp::relay::dkim::Signer;
use justobox_server::smtp::relay::dkim::Source;
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};
mod dkim_support;
#[allow(dead_code)]
mod dns_support;

const MESSAGE: &[u8] = b"From: one@example.test\r\nSubject: rotation\r\n\r\nbody\r\n";

struct Store(PathBuf);

impl Store {
    fn new() -> Self {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let directory = std::env::temp_dir().join(format!(
            "justobox-dkim-store-{}",
            u64::from_ne_bytes(random)
        ));
        std::fs::create_dir(&directory).unwrap();
        Self::restrict(&directory);
        Self(directory)
    }

    fn restrict(directory: &Path) {
        #[cfg(not(unix))]
        let _ = directory;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(directory, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_justobox-server"));
        command
            .args(args)
            .env("JUSTOBOX_OUTBOUND_SENDER", "one@example.test")
            .env("JUSTOBOX_DKIM_GENERATIONS", &self.0)
            .env_remove("JUSTOBOX_DB_PASSWORD_FILE")
            .env_remove("JUSTOBOX_DKIM_SELECTOR")
            .env_remove("JUSTOBOX_DKIM_KEY_FILE")
            .env_remove("JUSTOBOX_DNS_SERVER");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn observe(&self, dns: &dns_support::Server, selector: &str) -> Output {
        self.command(&["dkim-check", selector])
            .env("JUSTOBOX_DNS_SERVER", dns.address().to_string())
            .output()
            .unwrap()
    }

    fn record(&self, selector: &str) -> String {
        let output = self.run(&["dkim-record", selector]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn generation(&self, selector: &str) -> PathBuf {
        std::fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.is_dir()
                    && std::fs::read_to_string(path.join("manifest.json"))
                        .is_ok_and(|manifest| manifest.contains(selector))
            })
            .unwrap_or_else(|| panic!("no generation for {selector}"))
    }

    fn active(&self) -> String {
        std::fs::read_to_string(self.0.join("active")).unwrap_or_default()
    }

    fn activate(&self, selector: &str, dns: &[&dns_support::Server]) -> Output {
        self.command(&["dkim-activate", selector])
            .env(
                "JUSTOBOX_DNS_SERVER",
                dns.iter()
                    .map(|server| server.address().to_string())
                    .collect::<Vec<_>>()
                    .join(","),
            )
            .output()
            .unwrap()
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn published_key(record: &str) -> String {
    record
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix('"')
                .and_then(|chunk| chunk.strip_suffix('"'))
        })
        .collect::<String>()
        .split_once("p=")
        .unwrap()
        .1
        .to_string()
}

fn succeeded(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn refused(output: &Output, guidance: &str) {
    assert!(!output.status.success(), "must be refused");
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(guidance), "{stderr}");
    assert!(!stderr.contains("PRIVATE"), "{stderr}");
}

#[test]
fn preparing_a_selector_publishes_its_record_without_changing_signing() {
    let store = Store::new();

    let stdout = succeeded(&store.run(&["dkim-prepare", "s1"]));

    assert!(stdout.contains("s1._domainkey.example.test. IN TXT ("));
    assert!(stdout.contains("dkim-check s1"));
    assert!(!stdout.contains("PRIVATE"));
    assert_eq!(store.active(), "", "preparing must not activate signing");
    let signer = Signer::load(
        "one@example.test",
        "s1",
        store.generation("s1").join("key.pem").to_str().unwrap(),
    )
    .unwrap();
    let record = stdout
        .lines()
        .take_while(|line| line.contains('"') || line.contains("IN TXT") || *line == ")")
        .collect::<Vec<_>>()
        .join("\n");
    let record = format!("{}\n", record);
    assert!(dkim_support::verifies(
        &signer.sign(MESSAGE).unwrap(),
        &record
    ));
}

#[test]
fn preparing_rejects_invalid_or_reused_selectors_without_touching_the_store() {
    let store = Store::new();

    succeeded(&store.run(&["dkim-prepare", "s1"]));
    let before = std::fs::read_dir(&store.0).unwrap().count();

    refused(&store.run(&["dkim-prepare", "s1"]), "already");
    for selector in ["bad; p=injected", "bad..selector", ""] {
        refused(&store.run(&["dkim-prepare", selector]), "selector");
    }
    assert_eq!(std::fs::read_dir(&store.0).unwrap().count(), before);
}

#[test]
fn activation_requires_two_independent_resolvers_and_a_matching_recheck() {
    let store = Store::new();
    succeeded(&store.run(&["dkim-prepare", "s1"]));
    let key = published_key(&store.record("s1"));

    let matching = || dns_support::Server::lifecycle(vec![format!("v=DKIM1; p={key}")]);
    let first = matching();
    refused(&store.activate("s1", &[&first]), "independent resolvers");
    refused(
        &store.activate("s1", &[&first, &first]),
        "independent resolvers",
    );
    succeeded(&store.observe(&matching(), "s1"));
    succeeded(&store.run(&["dkim-prepare", "s2"]));
    let other = store.record("s2");
    let wrong =
        dns_support::Server::lifecycle(vec![format!("v=DKIM1; p={}", published_key(&other))]);
    refused(&store.activate("s1", &[&matching(), &wrong]), "match");
    assert_eq!(store.active(), "");

    std::fs::write(store.generation("s1").join("manifest.pending"), "partial").unwrap();
    std::fs::write(store.0.join("pending-active"), "partial").unwrap();
    succeeded(&store.activate("s1", &[&matching(), &matching()]));
    assert_eq!(store.active().len(), 32);
}

#[test]
fn the_worker_adopts_the_active_generation_per_attempt_and_never_signs_without_one() {
    let store = Store::new();

    assert!(Source::managed("one@example.test", &store.0).is_err());
    let first = activated(&store, "s1");

    let source = Source::managed("one@example.test", &store.0).unwrap();
    assert_eq!(source.signer().unwrap().unwrap().selector(), "s1");

    let second = activated(&store, "s2");

    assert_eq!(source.signer().unwrap().unwrap().selector(), "s2");
    assert!(dkim_support::verifies(
        &source.signer().unwrap().unwrap().sign(MESSAGE).unwrap(),
        &second
    ));
    assert!(!dkim_support::verifies(
        &source.signer().unwrap().unwrap().sign(MESSAGE).unwrap(),
        &first
    ));

    let active = store.active();
    std::fs::write(store.0.join("active"), "missing").unwrap();
    assert!(source.signer().is_err());
    refused(&store.run(&["dkim-retire", "s2"]), "no active DKIM key");
    std::fs::write(store.0.join("active"), active).unwrap();

    assert_eq!(source.signer().unwrap().unwrap().selector(), "s2");
}

fn activated(store: &Store, selector: &str) -> String {
    succeeded(&store.run(&["dkim-prepare", selector]));
    let record = store.record(selector);
    let key = published_key(&record);
    let dns = dns_support::Server::lifecycle(vec![format!("v=DKIM1; p={key}")]);
    let other = dns_support::Server::lifecycle(vec![format!("v=DKIM1; p={key}")]);
    succeeded(&store.activate(selector, &[&dns, &other]));
    record
}

#[test]
fn retirement_and_status_expose_each_generation_without_private_material() {
    let store = Store::new();
    activated(&store, "s1");
    activated(&store, "s2");

    refused(&store.run(&["dkim-retire", "s2"]), "active");
    let stdout = succeeded(&store.run(&["dkim-retire", "s1"]));
    assert!(stdout.contains("DNS"));

    let status = succeeded(&store.run(&["dkim-status"]));
    let s1 = status.lines().find(|line| line.contains(" s1 ")).unwrap();
    let s2 = status.lines().find(|line| line.contains(" s2 ")).unwrap();
    assert!(s1.contains("retired"), "{s1}");
    assert!(s2.contains("active"), "{s2}");
    assert!(status.lines().all(|line| !line.contains("PRIVATE")));
    assert_eq!(
        store.active(),
        store
            .generation("s2")
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
    );
}

#[test]
fn a_generation_cannot_be_activated_for_another_domain_or_alongside_manual_signing() {
    let store = Store::new();
    activated(&store, "s1");

    let output = store
        .command(&["dkim-activate", "s1"])
        .env("JUSTOBOX_OUTBOUND_SENDER", "two@other.test")
        .env("JUSTOBOX_DNS_SERVER", "127.0.0.1:53,127.0.0.2:53")
        .output()
        .unwrap();
    refused(&output, "example.test");
    assert!(Source::managed("two@other.test", &store.0).is_err());
    assert!(Source::managed("two@example.test", &store.0).is_err());
    assert!(Source::managed("one@example.test", &store.0).is_ok());

    let output = store
        .command(&["dkim-status"])
        .env("JUSTOBOX_DKIM_SELECTOR", "manual")
        .env("JUSTOBOX_DKIM_KEY_FILE", "manual-key")
        .output()
        .unwrap();
    refused(&output, "JUSTOBOX_DKIM_GENERATIONS");
}

#[test]
fn a_running_worker_refuses_a_restored_pointer_to_a_retired_key() {
    let store = Store::new();
    activated(&store, "s1");
    let retired_pointer = store.active();
    let source = Source::managed("one@example.test", &store.0).unwrap();
    activated(&store, "s2");
    succeeded(&store.run(&["dkim-retire", "s1"]));

    std::fs::write(store.0.join("active"), retired_pointer).unwrap();

    assert!(source.signer().is_err());
}
