//! One-shot operator DNS observation; never enables signing or alters delivery.
use super::{cli, Signer};
use crate::{configuration, mailbox::Error};
use hickory_resolver::{
    config::{NameServerConfig, ResolverConfig},
    net::runtime::TokioRuntimeProvider,
    Resolver,
};
use std::{net::SocketAddr, time::Duration};
mod answers;
mod record;

const LOOKUP_FAILED: &str =
    "DNS lookup failed; check resolver reachability and DNS service, then retry.";
const MISSING: &str =
    "No DKIM TXT record; publish dkim-record output and retry after DNS caches expire.";

pub fn check(selector: Option<String>) -> Result<(), Error> {
    let Some(selector) = selector else {
        return manual();
    };
    cli::check(&selector).inspect_err(|_| {
        eprintln!(
            "DKIM: set JUSTOBOX_DNS_SERVER to one or more trusted DNS resolver IP:port values."
        );
    })
}

fn manual() -> Result<(), Error> {
    let signer = super::operator_signer()?;
    let server = server().inspect_err(|_| {
        eprintln!("DKIM: set JUSTOBOX_DNS_SERVER to a trusted DNS resolver IP:port (for example 1.1.1.1:53).");
    })?;
    let name = format!("{}.", signer.dns_name());
    match verify(&signer, server) {
        Ok(()) => {
            println!("DKIM DNS key matches {name} via {server}. This is one resolver observation, not proof of global propagation or provider acceptance.");
            Ok(())
        }
        Err(message) => failed(message),
    }
}

fn failed(message: &str) -> Result<(), Error> {
    eprintln!("DKIM: {message}");
    Err("DKIM DNS verification failed".into())
}

/// One bounded observation of the signer's record through `server`.
pub(super) fn verify(signer: &Signer, server: SocketAddr) -> Result<(), &'static str> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| LOOKUP_FAILED)?;
    let name = format!("{}.", signer.dns_name());
    let result = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), lookup(&name, server)).await
    });
    let expected = super::public_key::spki(signer.key.public().as_ref());
    result
        .unwrap_or(Err(LOOKUP_FAILED))
        .and_then(|records| record::verify(&records, &expected))
}

fn server() -> Result<SocketAddr, Error> {
    configuration::dns_resolvers()?.first().copied().ok_or_else(|| {
        eprintln!("DKIM: set JUSTOBOX_DNS_SERVER to a trusted DNS resolver IP:port (for example 1.1.1.1:53).");
        "JUSTOBOX_DNS_SERVER is required".into()
    })
}

async fn lookup(name: &str, server: SocketAddr) -> Result<Vec<Vec<u8>>, &'static str> {
    let mut nameserver = NameServerConfig::tcp(server.ip());
    nameserver.connections[0].port = server.port();
    let config = ResolverConfig::from_name_servers(vec![nameserver]);
    let mut builder = Resolver::builder_with_config(config, TokioRuntimeProvider::default());
    builder.options_mut().timeout = Duration::from_secs(2);
    builder.options_mut().attempts = 1;
    builder.options_mut().cache_size = 0;
    builder.options_mut().preserve_intermediates = true;
    let resolver = builder.build().map_err(|_| LOOKUP_FAILED)?;
    let answer = resolver.txt_lookup(name).await.map_err(|error| {
        if error.is_no_records_found() {
            MISSING
        } else {
            LOOKUP_FAILED
        }
    })?;
    answers::records(name, answer.answers())
}
