//! Native database fixtures for the Ansible bootstrap; no application protocol framework.
use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

const BOOTSTRAP: &str = include_str!("../../../ansible/roles/postgres/files/bootstrap.sql");

#[test]
#[ignore = "owns a disposable PostgreSQL container and volume"]
fn when_a_server_is_bootstrapped_twice_roles_remain_restricted_and_passwords_are_preserved() {
    let database = Database::empty();
    database.bootstrap_successfully();
    let original = database.role_passwords();
    database.bootstrap_successfully();
    assert_eq!(database.role_passwords(), original);
    assert_eq!(database.query("SELECT count(*) FROM pg_roles WHERE rolname IN ('justobox_runtime','justobox_migrator') AND NOT (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls)"), "2");
    assert_eq!(database.query("SELECT has_database_privilege('justobox_runtime','justobox','CREATE'),has_database_privilege('justobox_runtime','justobox','TEMP')"), "f|f");
    assert_eq!(database.query("\\connect justobox\nSELECT has_schema_privilege('justobox_runtime','justobox','USAGE'),has_schema_privilege('justobox_runtime','justobox','CREATE')"), "t|f");
}

#[test]
#[ignore = "owns a disposable PostgreSQL container and volume"]
fn when_an_existing_runtime_role_is_privileged_bootstrap_refuses_it() {
    let database = Database::empty();
    database.query("CREATE ROLE justobox_runtime LOGIN SUPERUSER");
    let result = database.bootstrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("must be unprivileged"));
}

#[test]
#[ignore = "owns a disposable PostgreSQL container and volume"]
fn when_an_existing_runtime_role_inherits_another_role_bootstrap_refuses_it() {
    let database = Database::empty();
    database.query("CREATE ROLE other_role; CREATE ROLE justobox_runtime LOGIN; GRANT other_role TO justobox_runtime");
    assert!(!database.bootstrap().status.success());
}

struct Database {
    name: String,
}

#[test]
#[ignore = "owns a disposable PostgreSQL container and volume"]
fn when_runtime_has_legacy_creation_grants_bootstrap_removes_them() {
    let database = Database::empty();
    database.bootstrap_successfully();
    database.query("GRANT CREATE, TEMP ON DATABASE justobox TO justobox_runtime");
    database.query("\\connect justobox\nGRANT CREATE ON SCHEMA justobox TO justobox_runtime");
    database.bootstrap_successfully();
    assert_eq!(database.query("SELECT has_database_privilege('justobox_runtime','justobox','CREATE'),has_database_privilege('justobox_runtime','justobox','TEMP')"), "f|f");
    assert_eq!(
        database.query(
            "\\connect justobox\nSELECT has_schema_privilege('justobox_runtime','justobox','CREATE')"
        ),
        "f"
    );
}

#[test]
#[ignore = "owns a disposable PostgreSQL container and volume"]
fn when_runtime_owns_the_database_bootstrap_refuses_it() {
    let database = Database::empty();
    database.query("CREATE ROLE justobox_runtime LOGIN");
    database.query("CREATE DATABASE justobox OWNER justobox_runtime");
    assert!(!database.bootstrap().status.success());
}

impl Database {
    fn empty() -> Self {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let database = Self {
            name: format!("justobox-ansible-{}-{timestamp}", std::process::id()),
        };
        successful(
            database
                .compose()
                .args(["up", "-d", "--wait", "--wait-timeout", "90"])
                .output()
                .unwrap(),
        );
        database
    }

    fn compose(&self) -> Command {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../ansible/tests/compose.database.yml");
        let mut command = Command::new("docker");
        command
            .args(["compose", "-f"])
            .arg(file)
            .args(["-p", &self.name]);
        command
    }

    fn sql(&self, sql: &str) -> Output {
        let mut child = self
            .compose()
            .args([
                "exec",
                "-T",
                "-e",
                "JUSTOBOX_RUNTIME_PASSWORD=fixture-runtime-password",
                "-e",
                "JUSTOBOX_MIGRATOR_PASSWORD=fixture-migrator-password",
                "db",
                "psql",
                "-X",
                "-q",
                "-A",
                "-t",
                "-U",
                "postgres",
                "-d",
                "postgres",
                "-v",
                "ON_ERROR_STOP=1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(sql.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn bootstrap(&self) -> Output {
        // Connect to the pre-existing administrative database for first bootstrap.
        self.sql(&format!("\\connect postgres\n{BOOTSTRAP}"))
    }

    fn bootstrap_successfully(&self) {
        successful(self.bootstrap());
    }

    fn query(&self, sql: &str) -> String {
        String::from_utf8(successful(self.sql(sql)).stdout)
            .unwrap()
            .trim()
            .to_owned()
    }

    fn role_passwords(&self) -> String {
        self.query("SELECT rolname,rolpassword FROM pg_authid WHERE rolname IN ('justobox_runtime','justobox_migrator') ORDER BY rolname")
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        let _ = self
            .compose()
            .args(["down", "--volumes", "--remove-orphans"])
            .output();
    }
}

fn successful(result: Output) -> Output {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    result
}
