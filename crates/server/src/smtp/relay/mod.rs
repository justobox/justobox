//! Opt-in, account-authorized outbound dispatch.
mod config;
mod direct;
pub mod dkim;
pub mod one_shot;
mod policy;
mod queue;
mod transport;

use crate::{configuration, database, mailbox::Error};
use config::{Config, Route};
use std::time::Duration;

const MAX_AGE_SECONDS: f64 = 48.0 * 60.0 * 60.0;
const MAX_ATTEMPTS: i32 = 32;
const INITIAL_RETRY_SECONDS: u64 = 60;
const MAX_RETRY_SECONDS: u64 = 21_600;
const MAX_RETRY_EXPONENT: i32 = 9;

pub fn cancel(id: i64) -> Result<(), Error> {
    let sender = configuration::outbound_sender()?;
    let token = config::secret(&configuration::outbound_token_file()?, 64)?;
    let mut db = database::connect(
        database::Role::Runtime,
        database::Application::OutboundCancel,
    )?;
    let mut tx = db.transaction()?;
    queue::authorize(&mut tx, &token, &sender)?;
    queue::cancel(&mut tx, &sender, id)?;
    tx.commit()?;
    println!("Pending recipients cancelled; external deliveries cannot be recalled.");
    Ok(())
}

pub fn run(once: bool) -> Result<(), Error> {
    run_with_route(once, false)
}

pub fn run_direct(once: bool) -> Result<(), Error> {
    run_with_route(once, true)
}

fn run_with_route(once: bool, direct: bool) -> Result<(), Error> {
    let config = Config::load(direct)?;
    poll(once, || dispatch(&config))
}

pub fn check_shared_direct() -> Result<(), Error> {
    let (domain, _, _) = shared_direct_config()?;
    let mut db = database::connect(
        database::Role::OutboundWorker,
        database::Application::Outbound,
    )?;
    let mut tx = db.transaction()?;
    queue::scope_worker(&mut tx, &domain)?;
    tx.rollback()?;
    Ok(())
}

pub fn run_shared_direct(once: bool) -> Result<(), Error> {
    let (domain, route, signer) = shared_direct_config()?;
    poll(once, || dispatch_shared(&route, &domain, &signer))
}

fn shared_direct_config() -> Result<(String, direct::Config, dkim::Source), Error> {
    let domain = configuration::outbound_domain()?.ok_or("JUSTOBOX_OUTBOUND_DOMAIN is required")?;
    let route = direct::Config::load(direct::Mode::Queued)?;
    let domain = domain.to_ascii_lowercase();
    if configuration::DkimStore::optional_root().is_some() {
        return Err("managed DKIM requires a single-sender worker".into());
    }
    let signer = dkim::Source::load(&format!("postmaster@{domain}"))?;
    if matches!(signer, dkim::Source::Manual(None)) {
        return Err("shared direct delivery requires DKIM configuration".into());
    }
    Ok((domain, route, signer))
}

fn poll(once: bool, mut dispatch: impl FnMut() -> Result<bool, Error>) -> Result<(), Error> {
    loop {
        let result = dispatch();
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
    let addresses = match &config.route {
        Route::Relay(relay) => relay.addresses().ok(),
        Route::Direct(_) => None,
    };
    let token = config::secret(&config.token_file, 64)?;
    let mut db = database::connect(database::Role::Runtime, database::Application::Outbound)?;
    let mut tx = db.transaction()?;
    tx.batch_execute("SET LOCAL synchronous_commit=on; SET LOCAL transaction_timeout='45s'; SET LOCAL idle_in_transaction_session_timeout='40s'")?;
    queue::authorize(&mut tx, &token, &config.sender)?;
    process(tx, &config.sender, |recipient, bytes| {
        deliver(config, addresses.as_deref(), recipient, bytes)
    })
}

fn dispatch_shared(
    route: &direct::Config,
    domain: &str,
    source: &dkim::Source,
) -> Result<bool, Error> {
    let mut db = database::connect(
        database::Role::OutboundWorker,
        database::Application::Outbound,
    )?;
    let mut tx = db.transaction()?;
    tx.batch_execute("SET LOCAL synchronous_commit=on; SET LOCAL transaction_timeout='45s'; SET LOCAL idle_in_transaction_session_timeout='40s'")?;
    let Some(sender) = queue::scope_worker(&mut tx, domain)? else {
        tx.commit()?;
        return Ok(false);
    };
    process(tx, &sender, |recipient, bytes| {
        // The active managed generation is adopted here, at the attempt boundary.
        match source.signer() {
            Ok(Some(signer)) => match signer.sign_for(&sender, bytes) {
                Ok(bytes) => route.deliver(&sender, recipient, &bytes),
                Err(dkim::SignError::Unsupported) => transport::Outcome::Failed(550),
                Err(dkim::SignError::Unavailable) => transport::Outcome::Retry(None),
            },
            Ok(None) => transport::Outcome::Retry(None),
            Err(_) => transport::Outcome::Retry(None),
        }
    })
    .map(|_| true)
}

fn process(
    mut tx: postgres::Transaction<'_>,
    sender: &str,
    send: impl FnOnce(&str, &[u8]) -> transport::Outcome,
) -> Result<bool, Error> {
    queue::maintain(&mut tx, sender)?;
    queue::record_poll(&mut tx)?;
    let Some(row) = queue::claim(&mut tx, sender)? else {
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
        || !policy::allowed(sender, &recipient, &bytes)
    {
        transport::Outcome::Failed(550)
    } else {
        send(&recipient, &bytes)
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
    addresses: Option<&[std::net::SocketAddr]>,
    recipient: &str,
    bytes: &[u8],
) -> transport::Outcome {
    // The active managed generation is adopted here, at the attempt boundary.
    let bytes = match config.dkim.signer() {
        Ok(signer) => match signed(signer.as_deref(), bytes) {
            Ok(bytes) => bytes,
            Err(dkim::SignError::Unsupported) => return transport::Outcome::Failed(550),
            Err(dkim::SignError::Unavailable) => return transport::Outcome::Retry(None),
        },
        Err(_) => {
            // Mail stays queued; a managed key that cannot be loaded never means unsigned delivery.
            eprintln!("justobox: DKIM key unavailable; delivery retried");
            return transport::Outcome::Retry(None);
        }
    };
    match (&config.route, addresses) {
        (Route::Relay(relay), Some(addresses)) => {
            transport::deliver(relay, addresses, &config.sender, recipient, &bytes)
        }
        (Route::Direct(direct), _) => direct.deliver(&config.sender, recipient, &bytes),
        _ => transport::Outcome::Retry(None),
    }
}

fn signed<'a>(
    signer: Option<&dkim::Signer>,
    bytes: &'a [u8],
) -> Result<std::borrow::Cow<'a, [u8]>, dkim::SignError> {
    match signer {
        Some(signer) => signer.sign(bytes).map(std::borrow::Cow::Owned),
        None => Ok(std::borrow::Cow::Borrowed(bytes)),
    }
}

fn retry_after(attempts: i32) -> Duration {
    Duration::from_secs(
        (INITIAL_RETRY_SECONDS * (1_u64 << attempts.min(MAX_RETRY_EXPONENT)))
            .min(MAX_RETRY_SECONDS),
    )
}

fn retry_status(status: &str, attempts: i32, age: f64) -> &str {
    if status == "pending" && (attempts >= MAX_ATTEMPTS - 1 || age >= MAX_AGE_SECONDS) {
        "failed"
    } else {
        status
    }
}

#[cfg(test)]
fn accept_test_socket(listener: std::net::TcpListener) -> std::net::TcpStream {
    listener.set_nonblocking(true).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                return socket;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "fixture received no connection"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("fixture could not accept connection: {error}"),
        }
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
