use super::{command, wire::Wire, Session};
use crate::{database, mailbox::Error, workers};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{net::TcpListener, sync::Arc};

pub fn run() -> Result<(), Error> {
    let certificates = std::fs::read(std::env::var("JULIM_TLS_CERT_FILE")?)?;
    let key = std::fs::read(std::env::var("JULIM_TLS_KEY_FILE")?)?;
    if certificates.len() > 65536 || key.len() > 65536 {
        return Err("TLS configuration too large".into());
    }
    let chain = rustls_pemfile::certs(&mut &certificates[..]).collect::<Result<Vec<_>, _>>()?;
    let key = rustls_pemfile::private_key(&mut &key[..])?.ok_or("TLS key missing")?;
    let config = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(chain, key)?,
    );
    let listener = TcpListener::bind(
        std::env::var("JULIM_SUBMISSION_BIND").unwrap_or_else(|_| "127.0.0.1:2465".into()),
    )?;
    workers::serve(listener, move |stream| {
        if let Ok(wire) = Wire::tls(stream, Arc::clone(&config)) {
            let _ = Session {
                wire,
                greeted: false,
                sender: false,
                recipients: Vec::new(),
                submission: true,
                credential: None,
                auth_attempts: 0,
            }
            .run();
        }
    })?;
    Ok(())
}

fn credentials(argument: &str) -> Option<(String, String)> {
    let (mechanism, encoded) = argument.split_once(' ')?;
    if !mechanism.eq_ignore_ascii_case("PLAIN") {
        return None;
    }
    let decoded = STANDARD.decode(encoded).ok()?;
    let value = std::str::from_utf8(&decoded).ok()?;
    let fields: Vec<_> = value.split('\0').collect();
    if fields.len() != 3 || (!fields[0].is_empty() && fields[0] != fields[1]) {
        return None;
    }
    let address = command::address(fields[1])?;
    let token = fields[2];
    if token.len() != 64
        || !token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    Some((address, token.to_owned()))
}

impl Session {
    pub(super) fn authenticate(&mut self, argument: &str) -> &'static str {
        if !self.greeted || self.sender || self.credential.is_some() {
            return "503 Invalid authentication sequence\r\n";
        }
        if self.auth_attempts >= 3 {
            return "454 Authentication attempt limit\r\n";
        }
        self.auth_attempts += 1;
        let Some((address, token)) = credentials(argument) else {
            return "501 Invalid AUTH PLAIN credentials\r\n";
        };
        match authorized(&address, &token) {
            Ok(true) => {
                self.credential = Some((address, token));
                "235 Authenticated\r\n"
            }
            Ok(false) => "535 Invalid credentials\r\n",
            Err(_) => "454 Authentication unavailable\r\n",
        }
    }
}

pub(super) fn authorized(address: &str, token: &str) -> Result<bool, Error> {
    let mut db = database::connect("julim_runtime", "julim-submission-auth")?;
    Ok(db
        .query_opt(
            "SELECT * FROM julim.submission_identity($1,$2)",
            &[&token, &address],
        )?
        .is_some())
}

pub(super) fn accept(
    credential: &(String, String),
    recipients: &[String],
    bytes: &[u8],
) -> Result<(), Error> {
    let mut db = database::connect("julim_runtime", "julim-submission")?;
    let mut tx = db.transaction()?;
    tx.batch_execute("SET LOCAL synchronous_commit = on; SET LOCAL statement_timeout = '10s'; SET LOCAL lock_timeout = '5s'")?;
    let identity = tx
        .query_opt(
            "SELECT * FROM julim.submission_identity($1,$2)",
            &[&credential.1, &credential.0],
        )?
        .ok_or("submission authorization revoked")?;
    let tenant: i64 = identity.get(0);
    let account: i64 = identity.get(1);
    let recipients: Vec<_> = recipients
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let remote = deliver_local(&mut tx, recipients, bytes)?;
    if !remote.is_empty() {
        enqueue(&mut tx, tenant, account, &credential.0, &remote, bytes)?;
    }
    tx.commit()?;
    Ok(())
}

fn deliver_local(
    tx: &mut postgres::Transaction<'_>,
    recipients: Vec<&String>,
    bytes: &[u8],
) -> Result<Vec<String>, Error> {
    let mut remote = Vec::new();
    for address in recipients {
        let local = tx.query_opt("SELECT * FROM julim.submission_recipient($1)", &[address])?;
        if let Some(local) = local {
            if !local.get::<_, bool>(2) {
                return Err("recipient disabled".into());
            }
            let target_tenant: i64 = local.get(0);
            let target_account: i64 = local.get(1);
            scope(tx, target_tenant, target_account)?;
            tx.execute(
                "INSERT INTO julim.messages(tenant_id,account_id,raw_message) VALUES($1,$2,$3)",
                &[&target_tenant, &target_account, &bytes],
            )?;
        } else {
            remote.push(address.clone());
        }
    }
    Ok(remote)
}

fn enqueue(
    tx: &mut postgres::Transaction<'_>,
    tenant: i64,
    account: i64,
    sender: &str,
    remote: &[String],
    bytes: &[u8],
) -> Result<(), Error> {
    scope(tx, tenant, account)?;
    let usage = tx.query_one("SELECT count(*),COALESCE(sum(octet_length(raw_message)),0)::bigint FROM julim.outbound_queue WHERE tenant_id=$1 AND account_id=$2 AND completed_at IS NULL", &[&tenant,&account])?;
    if usage.get::<_, i64>(0) >= 100
        || usage.get::<_, i64>(1) + bytes.len() as i64 > 100 * 1024 * 1024
    {
        return Err("outbound queue full".into());
    }
    tx.execute("INSERT INTO julim.outbound_queue(tenant_id,account_id,sender,recipients,raw_message) VALUES($1,$2,$3,$4,$5)", &[&tenant,&account,&sender,&remote,&bytes])?;
    Ok(())
}

fn scope(tx: &mut postgres::Transaction<'_>, tenant: i64, account: i64) -> Result<(), Error> {
    tx.query_one(
        "SELECT set_config('julim.tenant_id',$1,true),set_config('julim.account_id',$2,true)",
        &[&tenant.to_string(), &account.to_string()],
    )?;
    Ok(())
}
