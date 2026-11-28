#![forbid(unsafe_code)]

use justobox_server::{browser_auth, database, smtp, workers};
use std::env;
use std::net::TcpListener;
mod browser;
mod content;
mod events;
mod http;
mod jmap;

type Error = Box<dyn std::error::Error + Send + Sync>;

fn migrate() -> Result<(), Error> {
    let mut db = database::connect("justobox_migrator", "justobox-migrate")?;
    let mut transaction = db.transaction()?;
    transaction.batch_execute(include_str!("../../../migrations/001_foundation.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/002_mailbox.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/003_authentication.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/004_browser_sessions.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/005_submission.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/006_outbound.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/007_relay_scheduling.sql"))?;
    transaction.commit()?;
    Ok(())
}

fn ready() -> bool {
    let Ok(mut db) = database::connect("justobox_runtime", "justobox-http") else {
        return false;
    };
    let Ok(row) = db.query_one(
        "SELECT version, current_user::text FROM justobox.schema_version WHERE version = 7 AND (SELECT count(*) FROM justobox.schema_version WHERE version BETWEEN 3 AND 7)=5",
        &[],
    ) else {
        return false;
    };
    row.get::<_, i32>(0) == 7 && row.get::<_, String>(1) == "justobox_runtime"
}

fn run() -> Result<(), Error> {
    match env::args().nth(1).as_deref() {
        Some("migrate") => return migrate(),
        Some("password-hash") => {
            use std::io::Read;
            let mut password = Vec::new();
            std::io::stdin().take(1025).read_to_end(&mut password)?;
            println!("{}", browser_auth::hash_password(&password)?);
            return Ok(());
        }
        Some("smtp") => return smtp::run(),
        Some("submission") => return smtp::run_submission(),
        Some("certificate-install") => return smtp::certificates::install(),
        Some("certificate-status") => return smtp::certificates::status::report(),
        Some("outbound") => return smtp::relay::run(false),
        Some("outbound-once") => return smtp::relay::run(true),
        Some("outbound-cancel") => return smtp::relay::cancel(),
        Some("dkim-record") => return smtp::relay::dkim::record(),
        Some("dkim-check") => return smtp::relay::dkim::dns::check(),
        Some("smtp-check") => return smtp::check(),
        Some("check") => {
            return if ready() {
                Ok(())
            } else {
                Err("unavailable".into())
            }
        }
        Some(_) => return Err("unknown command".into()),
        None => (),
    }
    // Fail fast for missing credentials, while allowing the database to be offline.
    let password = std::fs::read(env::var("JUSTOBOX_DB_PASSWORD_FILE")?)?;
    if password.is_empty() || password.len() > 1024 {
        return Err("invalid secret length".into());
    }
    let listener =
        TcpListener::bind(env::var("JUSTOBOX_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into()))?;
    events::initialize();
    workers::serve(listener, http::handle)?;
    Ok(())
}

fn main() {
    if run().is_err() {
        // Connection errors can contain credentials or infrastructure details.
        eprintln!("justobox: operation failed; check configuration and database availability");
        std::process::exit(1);
    }
}
