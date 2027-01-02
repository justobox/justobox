use object_store::aws::{AmazonS3, AmazonS3Builder};
use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const IMAGE: &str =
    "rustfs/rustfs:1.0.7@sha256:69bd3c4d8d79b74723bfd68c9fbd9085155d4d4b44a5a136d87502f3075cc68c";

const POLICY: &str = r#"{
  "Version": "2012-10-17",
  "Statement": [
    {"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::attachments"]},
    {"Effect":"Allow","Action":["s3:GetObject","s3:PutObject","s3:DeleteObject"],"Resource":["arn:aws:s3:::attachments/*"]}
  ]
}"#;

pub struct RustFs {
    project: String,
    admin_key: String,
    admin_secret: String,
    access_key: String,
    secret_key: String,
    endpoint: String,
}

impl RustFs {
    pub fn new(project: &str) -> Self {
        Self {
            project: project.to_owned(),
            admin_key: random_hex(),
            admin_secret: random_hex(),
            access_key: random_hex(),
            secret_key: random_hex(),
            endpoint: String::new(),
        }
    }

    pub fn start_and_provision(&mut self) {
        checked(
            self.compose()
                .args(["up", "-d", "rustfs"])
                .output()
                .unwrap(),
        );
        let address = checked(
            self.compose()
                .args(["port", "rustfs", "9000"])
                .output()
                .unwrap(),
        );
        let address: std::net::SocketAddrV4 = address.trim().parse().unwrap();
        assert!(address.ip().is_loopback());
        self.endpoint = format!("http://{address}");
        self.wait_until_ready();
        self.provision();
    }

    pub fn check_bucket(&self, bucket: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_justobox-server"))
            .arg("storage-check")
            .env("JUSTOBOX_S3_ENDPOINT", &self.endpoint)
            .env("JUSTOBOX_S3_BUCKET", bucket)
            .env("JUSTOBOX_S3_REGION", "us-east-1")
            .env("JUSTOBOX_S3_ACCESS_KEY", &self.access_key)
            .env("JUSTOBOX_S3_SECRET_KEY", &self.secret_key)
            .output()
            .unwrap()
    }

    pub fn store(&self, bucket: &str) -> AmazonS3 {
        AmazonS3Builder::new()
            .with_endpoint(&self.endpoint)
            .with_allow_http(true)
            .with_region("us-east-1")
            .with_bucket_name(bucket)
            .with_access_key_id(&self.access_key)
            .with_secret_access_key(&self.secret_key)
            .build()
            .unwrap()
    }

    fn provision(&self) {
        self.admin(&["bucket", "create", "local/attachments"]);
        self.admin(&["bucket", "create", "local/other-bucket"]);
        self.admin(&[
            "admin",
            "user",
            "add",
            "local",
            &self.access_key,
            &self.secret_key,
        ]);
        self.create_policy();
        self.admin(&[
            "admin",
            "policy",
            "attach",
            "local",
            "attachments",
            "--user",
            &self.access_key,
        ]);
    }

    fn create_policy(&self) {
        let mut policy = self
            .rc()
            .args([
                "admin",
                "policy",
                "create",
                "local",
                "attachments",
                "/dev/stdin",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        policy
            .stdin
            .take()
            .unwrap()
            .write_all(POLICY.as_bytes())
            .unwrap();
        checked(policy.wait_with_output().unwrap());
    }

    fn admin(&self, args: &[&str]) {
        checked(self.rc().args(args).output().unwrap());
    }

    fn rc(&self) -> Command {
        let mut command = self.compose();
        command.args([
            "exec",
            "-T",
            "-e",
            &format!(
                "RC_HOST_local=http://{}:{}@127.0.0.1:9000",
                self.admin_key, self.admin_secret
            ),
            "rustfs",
            "rc",
        ]);
        command
    }

    fn wait_until_ready(&self) {
        let deadline = Instant::now() + Duration::from_secs(45);
        loop {
            let ready = self
                .compose()
                .args([
                    "exec",
                    "-T",
                    "rustfs",
                    "curl",
                    "-fsS",
                    "--max-time",
                    "2",
                    "http://127.0.0.1:9000/health/ready",
                ])
                .output()
                .unwrap();
            if ready.status.success() {
                return;
            }
            assert!(Instant::now() < deadline, "RustFS did not become ready");
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn compose(&self) -> Command {
        let mut command = Command::new("docker");
        for (key, _) in std::env::vars_os() {
            if key
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("COMPOSE_")
            {
                command.env_remove(key);
            }
        }
        command.current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        self.environment(&mut command);
        command.args([
            "compose",
            "-p",
            &self.project,
            "-f",
            "compose.yaml",
            "-f",
            "compose.storage.yaml",
        ]);
        command
    }

    pub fn environment(&self, command: &mut Command) {
        command
            .env("COMPOSE_DISABLE_ENV_FILE", "1")
            .env("JUSTOBOX_RUSTFS_IMAGE", IMAGE)
            .env("JUSTOBOX_S3_PORT", "0")
            .env("JUSTOBOX_RUSTFS_ACCESS_KEY", &self.admin_key)
            .env("JUSTOBOX_RUSTFS_SECRET_KEY", &self.admin_secret)
            .env("JUSTOBOX_S3_ACCESS_KEY", &self.access_key)
            .env("JUSTOBOX_S3_SECRET_KEY", &self.secret_key)
            .env("JUSTOBOX_S3_BUCKET", "attachments");
    }
}

impl Drop for RustFs {
    fn drop(&mut self) {
        if !self
            .compose()
            .args(["down", "--volumes"])
            .output()
            .is_ok_and(|output| output.status.success())
        {
            eprintln!(
                "Could not remove disposable Compose project {}",
                self.project
            );
        }
    }
}

fn checked(output: Output) -> String {
    assert!(
        output.status.success(),
        "RustFS fixture command failed: {}",
        output.status
    );
    String::from_utf8(output.stdout).unwrap()
}

fn random_hex() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).unwrap();
    format!("{:032X}", u128::from_be_bytes(bytes))
}
