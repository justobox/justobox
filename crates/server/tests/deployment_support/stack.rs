use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static NEXT: AtomicU64 = AtomicU64::new(0);
pub struct Stack {
    pub root: PathBuf,
    directory: PathBuf,
    project: String,
    delay: u64,
    http_port: String,
    browser_origin: String,
    submission: bool,
    rspamd_origin: String,
    storage: Option<crate::rustfs_support::RustFs>,
}

impl Stack {
    pub fn start() -> Self {
        Self::start_with_delay(0)
    }

    pub fn start_with_delay(delay: u64) -> Self {
        let stack = Self::prepare_project(delay);
        stack.start_services();
        stack
    }

    pub fn start_with_rspamd(origin: String) -> Self {
        let mut stack = Self::prepare_project(0);
        stack.rspamd_origin = origin;
        stack.start_services();
        stack
    }

    pub fn start_with_storage() -> Self {
        let mut stack = Self::prepare_project(0);
        let mut storage = crate::rustfs_support::RustFs::new(&stack.project);
        storage.start_and_provision();
        stack.storage = Some(storage);
        stack.start_services();
        stack
    }

    pub fn storage(&self) -> &crate::rustfs_support::RustFs {
        self.storage.as_ref().expect("stack configured with RustFS")
    }

    fn start_services(&self) {
        self.compose(&[
            "up",
            "--build",
            "--detach",
            "--wait",
            "--wait-timeout",
            "90",
        ]);
    }

    pub fn start_mailbox() -> Self {
        let stack = Self::prepare_project(0);
        stack.compose(&["build", "mailbox-tests", "migrate", "app", "smtp"]);
        stack.compose(&["up", "--detach", "--wait", "--wait-timeout", "90", "db"]);
        stack.compose(&["run", "--rm", "--no-deps", "migrate"]);
        stack
    }

    pub fn start_browser_with_clean_database(&self) {
        self.compose(&["down", "--volumes", "--remove-orphans"]);
        self.compose(&[
            "up",
            "--no-build",
            "--detach",
            "--wait",
            "--wait-timeout",
            "90",
        ]);
    }

    pub fn run_mailbox_tests(&self) {
        let status = self
            .command(&["run", "--rm", "--no-deps", "-T", "mailbox-tests"])
            .status()
            .expect("start mailbox tests in Compose");
        assert!(status.success(), "mailbox tests failed: {status}");
    }

    fn prepare_project(delay: u64) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let project = format!(
            "justobox-test-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let directory = root.join(format!(".test-secrets-{project}"));
        std::fs::create_dir(&directory).unwrap();
        let stack = Self {
            root,
            directory,
            project,
            delay,
            http_port: "0".into(),
            browser_origin: "http://127.0.0.1:8080".into(),
            submission: false,
            rspamd_origin: String::new(),
            storage: None,
        };
        stack.prepare();
        stack
    }

    fn prepare(&self) {
        std::fs::write(
            self.directory.join("init-delay.sh"),
            format!("#!/bin/sh\nsleep {}\n", self.delay),
        )
        .unwrap();

        let python = python();
        let status = Command::new(python)
            .arg(self.root.join("scripts/start.py"))
            .arg("--prepare-only")
            .arg("--secret-directory")
            .arg(&self.directory)
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "credential preparation failed");
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("docker");
        self.submission_environment(&mut command);
        command
            .current_dir(&self.root)
            .args([
                "compose",
                "--project-name",
                &self.project,
                "--file",
                "compose.yaml",
                "--file",
                "compose.test.yaml",
            ])
            .env("COMPOSE_PROFILES", "")
            .env("JUSTOBOX_OUTBOUND_SENDER", "one@example.test")
            .env("COMPOSE_DISABLE_ENV_FILE", "1")
            .env_remove("COMPOSE_ENV_FILES")
            .env("JUSTOBOX_SECRET_DIR", &self.directory)
            .env(
                "JUSTOBOX_TEST_INIT_SCRIPT",
                self.directory.join("init-delay.sh"),
            )
            .env("JUSTOBOX_HTTP_PORT", &self.http_port)
            .env("JUSTOBOX_BROWSER_ORIGIN", &self.browser_origin)
            .env("JUSTOBOX_SMTP_PORT", "0")
            .env("JUSTOBOX_RSPAMD_ORIGIN", &self.rspamd_origin);
        if self.submission {
            command.args(["--profile", "submission"]);
        }
        if let Some(storage) = &self.storage {
            storage.environment(&mut command);
            command.args(["--file", "compose.storage.yaml"]);
        }
        if std::env::var_os("JUSTOBOX_TEST_CACHE_FROM").is_some_and(|cache| !cache.is_empty()) {
            command.args(["--file", "compose.test-cache.yaml"]);
        }
        command.args(args);
        command
    }

    fn submission_environment(&self, command: &mut Command) {
        if self.submission {
            command
                .env(
                    "JUSTOBOX_TLS_CERT_FILE",
                    self.root
                        .join("crates/server/tests/submission_support/cert.pem"),
                )
                .env(
                    "JUSTOBOX_TLS_KEY_FILE",
                    self.root
                        .join("crates/server/tests/submission_support/key.pem"),
                )
                .env("JUSTOBOX_SUBMISSION_PORT", "0");
        }
    }

    pub fn compose(&self, args: &[&str]) -> String {
        let output = self.command(args).output().unwrap();
        if !output.status.success() {
            eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        }
        checked(output)
    }

    /// Runs a Compose command whose failure is part of the case under test.
    pub fn compose_exit(&self, args: &[&str]) -> bool {
        self.command(args).output().unwrap().status.success()
    }

    pub fn input(&self, args: &[&str], input: &[u8]) -> String {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        checked(child.wait_with_output().unwrap())
    }

    pub fn sql(&self, query: &str) -> String {
        self.input(
            &[
                "exec",
                "-T",
                "db",
                "psql",
                "-U",
                "justobox_bootstrap",
                "-d",
                "justobox",
                "-v",
                "ON_ERROR_STOP=1",
                "-At",
            ],
            query.as_bytes(),
        )
    }

    pub fn port(&self, service: &str, port: &str) -> u16 {
        self.compose(&["port", service, port])
            .trim()
            .rsplit_once(':')
            .unwrap()
            .1
            .parse()
            .unwrap()
    }

    pub fn browser_origin(&self) -> &str {
        &self.browser_origin
    }

    pub fn outbound_once(&self, token: &str, address: &str) {
        assert!(self.outbound_result(token, address, &[]));
    }

    pub fn outbound_result(&self, token: &str, address: &str, environment: &[&str]) -> bool {
        self.outbound_start(token, address, environment)
            .wait()
            .unwrap()
            .success()
    }

    pub fn outbound_start(
        &self,
        token: &str,
        address: &str,
        environment: &[&str],
    ) -> std::process::Child {
        self.outbound_command(token, address, environment, &["outbound-once"])
    }

    pub fn cancel_outbound(&self, token: &str, id: &str) -> bool {
        self.outbound_command(token, "127.0.0.1:1", &[], &["outbound-cancel", id])
            .wait()
            .unwrap()
            .success()
    }

    fn outbound_command(
        &self,
        token: &str,
        address: &str,
        environment: &[&str],
        command: &[&str],
    ) -> std::process::Child {
        let certificate = format!(
            "{}:/run/relay-ca.pem:ro",
            self.root
                .join("crates/server/tests/submission_support/cert.pem")
                .display()
        );
        let signing_key = format!(
            "{}:/run/dkim-key.pem:ro",
            self.root
                .join("crates/server/tests/submission_support/key.pem")
                .display()
        );
        let mut args = vec![
            "run",
            "--rm",
            "-T",
            "--no-deps",
            "--volume",
            &certificate,
            "--volume",
            &signing_key,
            "-e",
            "JUSTOBOX_OUTBOUND_TOKEN_FILE=/dev/stdin",
            "-e",
            "JUSTOBOX_OUTBOUND_SENDER=one@example.test",
            "-e",
            "JUSTOBOX_RELAY_NAME=localhost",
            "-e",
            "JUSTOBOX_RELAY_CA_FILE=/run/relay-ca.pem",
        ];
        let address = format!("JUSTOBOX_RELAY_ADDRESS={address}");
        args.extend(["-e", &address]);
        for value in environment {
            args.extend(["-e", value]);
        }
        args.push("app");
        args.extend(command);
        outbound_child(self.command(&args), token)
    }

    pub fn enable_submission(&mut self) {
        self.submission = true;
        self.compose(&["up", "--detach", "--no-deps", "submission"]);
        let deadline = Instant::now() + Duration::from_secs(20);
        while std::net::TcpStream::connect(("127.0.0.1", self.port("submission", "2465"))).is_err()
        {
            assert!(Instant::now() < deadline, "submission did not listen");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn enable_browser(&mut self) {
        self.http_port = self.port("app", "8080").to_string();
        self.browser_origin = format!("http://127.0.0.1:{}", self.http_port);
        self.replace("app");
    }

    pub fn configure_origin(&mut self, origin: &str) {
        self.browser_origin = origin.into();
    }

    pub fn wait_ready(&self, status: u16) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let observed = super::http::readiness(self);
            if observed == status {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "readiness did not recover: expected {status}, last status {observed}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn restart(&self, service: &str) {
        self.compose(&["up", "--detach", "--wait", "--no-deps", service]);
    }

    pub fn replace(&self, service: &str) {
        self.compose(&["up", "--detach", "--force-recreate", "--no-deps", service]);
        self.wait_ready(200);
    }

    pub fn backup(&self) -> String {
        self.compose(&[
            "exec",
            "-T",
            "db",
            "pg_dump",
            "-U",
            "justobox_bootstrap",
            "-d",
            "justobox",
            "--data-only",
            "--table=justobox.accounts",
            "--table=justobox.messages",
            "--table=justobox.inbound_spam_results",
            "--table=justobox.messages_id_seq",
        ])
    }

    pub fn restore(&self, archive: &str) {
        self.input(
            &[
                "exec",
                "-T",
                "db",
                "psql",
                "-U",
                "justobox_bootstrap",
                "-d",
                "justobox",
                "-v",
                "ON_ERROR_STOP=1",
                "--single-transaction",
            ],
            archive.as_bytes(),
        );
    }
}

fn outbound_child(mut command: Command, token: &str) -> std::process::Child {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(token.as_bytes())
        .unwrap();
    child
}

fn checked(output: Output) -> String {
    // SQL can contain credentials. Never print subprocess input or output on failure.
    assert!(
        output.status.success(),
        "isolated Compose operation failed: {}",
        output.status
    );
    String::from_utf8(output.stdout).unwrap()
}

fn python() -> String {
    if let Ok(value) = std::env::var("JUSTOBOX_TEST_PYTHON") {
        return value;
    }
    ["python3", "python", "py"]
        .iter()
        .find(|name| {
            Command::new(name)
                .arg("--version")
                .output()
                .is_ok_and(|output| output.status.success())
        })
        .expect("Python 3 is required for credential automation")
        .to_string()
}

impl Drop for Stack {
    fn drop(&mut self) {
        let result = self
            .command(&["down", "--volumes", "--remove-orphans"])
            .output();
        if result.is_ok_and(|output| output.status.success()) {
            // The directory was created exclusively by this fixture under its workspace.
            for role in ["bootstrap", "migrator", "runtime", "init-delay.sh"] {
                let _ = std::fs::remove_file(self.directory.join(role));
            }
            let _ = std::fs::remove_dir(&self.directory);
        } else {
            eprintln!(
                "test cleanup failed for {}; credentials retained for operator recovery",
                self.project
            );
        }
    }
}
