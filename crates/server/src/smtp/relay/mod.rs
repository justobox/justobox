//! Opt-in, account-authorized relay dispatch. No direct MX delivery.
mod config;
pub mod dkim;
mod policy;
mod queue;
mod transport;

use crate::{database, mailbox::Error};
use config::Config;
use std::time::Duration;

const MAX_AGE_SECONDS: f64 = 48.0 * 60.0 * 60.0;
const MAX_ATTEMPTS: i32 = 32;

pub fn cancel() -> Result<(), Error> {
    let id: i64 = std::env::args()
        .nth(2)
        .ok_or("queue ID required")?
        .parse()?;
    let sender = std::env::var("JUSTOBOX_OUTBOUND_SENDER")?;
    let token = config::secret(&std::env::var("JUSTOBOX_OUTBOUND_TOKEN_FILE")?, 64)?;
    let mut db = database::connect("justobox_runtime", "justobox-outbound-cancel")?;
    let mut tx = db.transaction()?;
    queue::authorize(&mut tx, &token, &sender)?;
    queue::cancel(&mut tx, &sender, id)?;
    tx.commit()?;
    println!("Pending recipients cancelled; external deliveries cannot be recalled.");
    Ok(())
}

pub fn run(once: bool) -> Result<(), Error> {
    let config = Config::load()?;
    loop {
        let result = dispatch(&config);
        if once {
            return result.map(|_| ());
        }
        if !matches!(result, Ok(true)) {
            // Relay text, MIME, addresses and credentials never enter logs.
            if result.is_err() {
                eprintln!("justobox: outbound unavailable; queued mail retained");
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

fn dispatch(config: &Config) -> Result<bool, Error> {
    // Resolve configured relay before opening a locking transaction.
    let addresses = config.addresses();
    let token = config::secret(&std::env::var("JUSTOBOX_OUTBOUND_TOKEN_FILE")?, 64)?;
    let mut db = database::connect("justobox_runtime", "justobox-outbound")?;
    let mut tx = db.transaction()?;
    tx.batch_execute("SET LOCAL synchronous_commit=on; SET LOCAL transaction_timeout='45s'; SET LOCAL idle_in_transaction_session_timeout='40s'")?;
    queue::authorize(&mut tx, &token, &config.sender)?;
    queue::maintain(&mut tx)?;
    let Some(row) = queue::claim(&mut tx, &config.sender)? else {
        tx.commit()?;
        return Ok(false);
    };
    let recipient: String = row.get(1);
    let bytes: Vec<u8> = row.get(2);
    let attempts: i32 = row.get("attempts");
    let age: f64 = row.get("age_seconds");
    let outcome = if age > MAX_AGE_SECONDS
        || attempts >= MAX_ATTEMPTS
        || row.get::<_, bool>("hosted")
        || !policy::allowed(&config.sender, &recipient, &bytes)
    {
        transport::Outcome::Failed(550)
    } else {
        match addresses {
            Ok(addresses) => deliver(config, &addresses, &recipient, &bytes),
            Err(_) => transport::Outcome::Retry(None),
        }
    };
    let (status, code) = outcome.stored();
    let status = retry_status(status, attempts, age);
    let delay = (MAX_AGE_SECONDS - age).clamp(0.0, retry_after(attempts).as_secs_f64());
    queue::record(&mut tx, &row, status, code, delay)?;
    tx.commit()?;
    Ok(true)
}

fn deliver(
    config: &Config,
    addresses: &[std::net::SocketAddr],
    recipient: &str,
    bytes: &[u8],
) -> transport::Outcome {
    let signed;
    let bytes = if let Some(signer) = &config.dkim {
        signed = match signer.sign(bytes) {
            Ok(signed) => signed,
            Err(dkim::SignError::Unsupported) => return transport::Outcome::Failed(550),
            Err(dkim::SignError::Unavailable) => return transport::Outcome::Retry(None),
        };
        &signed
    } else {
        bytes
    };
    transport::deliver(config, addresses, recipient, bytes)
}

fn retry_after(attempts: i32) -> Duration {
    Duration::from_secs((60 * (1_u64 << attempts.min(9))).min(21600))
}

fn retry_status(status: &str, attempts: i32, age: f64) -> &str {
    if status == "pending" && (attempts >= MAX_ATTEMPTS - 1 || age >= MAX_AGE_SECONDS) {
        "failed"
    } else {
        status
    }
}

#[cfg(test)]
mod scheduling_tests {
    use super::*;

    #[test]
    fn retries_double_until_the_six_hour_cap() {
        assert_eq!(retry_after(0), Duration::from_secs(60));
        assert_eq!(retry_after(1), Duration::from_secs(120));
        assert_eq!(retry_after(31), Duration::from_secs(21600));
    }

    #[test]
    fn a_retry_at_the_attempt_or_age_limit_is_terminal() {
        assert_eq!(retry_status("pending", 30, 60.0), "pending");
        assert_eq!(retry_status("pending", 31, 60.0), "failed");
        assert_eq!(retry_status("pending", 0, MAX_AGE_SECONDS), "failed");
        assert_eq!(retry_status("delivered", 31, f64::INFINITY), "delivered");
    }
}
