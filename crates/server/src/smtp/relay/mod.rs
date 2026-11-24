//! Opt-in, account-authorized relay dispatch. No direct MX delivery.
mod config;
pub mod dkim;
mod policy;
mod transport;

use crate::{database, mailbox::Error};
use config::Config;
use std::time::Duration;

pub fn cancel() -> Result<(), Error> {
    let id: i64 = std::env::args()
        .nth(2)
        .ok_or("queue ID required")?
        .parse()?;
    let sender = std::env::var("JULIM_OUTBOUND_SENDER")?;
    let token = config::secret(&std::env::var("JULIM_OUTBOUND_TOKEN_FILE")?, 64)?;
    let mut db = database::connect("julim_runtime", "julim-outbound-cancel")?;
    let cancelled: bool = db
        .query_one(
            "SELECT julim.outbound_cancel($1,$2,$3)",
            &[&token, &sender, &id],
        )?
        .get(0);
    if !cancelled {
        return Err("queue entry unavailable for cancellation".into());
    }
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
                eprintln!("julim: outbound unavailable; queued mail retained");
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

fn dispatch(config: &Config) -> Result<bool, Error> {
    // Resolve configured relay before opening a locking transaction.
    let addresses = config.addresses();
    let token = config::secret(&std::env::var("JULIM_OUTBOUND_TOKEN_FILE")?, 64)?;
    let mut db = database::connect("julim_runtime", "julim-outbound")?;
    let mut tx = db.transaction()?;
    tx.batch_execute("SET LOCAL synchronous_commit=on; SET LOCAL transaction_timeout='45s'; SET LOCAL idle_in_transaction_session_timeout='40s'")?;
    let Some(row) = tx.query_opt(
        "SELECT * FROM julim.outbound_next($1,$2)",
        &[&token, &config.sender],
    )?
    else {
        tx.commit()?;
        return Ok(false);
    };
    let recipient: String = row.get(1);
    let bytes: Vec<u8> = row.get(2);
    let outcome = if row.get::<_, bool>(3)
        || row.get::<_, bool>(4)
        || !policy::allowed(&config.sender, &recipient, &bytes)
    {
        transport::Outcome::Failed(550)
    } else {
        match addresses {
            Ok(addresses) => deliver(config, &addresses, &recipient, &bytes),
            Err(_) => transport::Outcome::Retry(None),
        }
    };
    record(&mut tx, config, &token, &row, outcome)?;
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

fn record(
    tx: &mut postgres::Transaction<'_>,
    config: &Config,
    token: &str,
    row: &postgres::Row,
    outcome: transport::Outcome,
) -> Result<(), Error> {
    let (status, code) = outcome.stored();
    let recipient: &str = row.get(1);
    let recorded: bool = tx
        .query_one(
            "SELECT julim.outbound_finish($1,$2,$3,$4,$5,$6)",
            &[
                &token,
                &config.sender,
                &row.get::<_, i64>(0),
                &recipient,
                &status,
                &code,
            ],
        )?
        .get(0);
    if !recorded {
        return Err("outbound claim unavailable".into());
    }
    Ok(())
}
