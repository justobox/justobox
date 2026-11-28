//! One-shot operator DNS observation; never enables signing or alters delivery.
use crate::mailbox::Error;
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

pub fn check() -> Result<(), Error> {
    let signer = super::operator_signer()?;
    let server: SocketAddr = std::env::var("JUSTOBOX_DNS_SERVER")
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|address: &SocketAddr| address.port() != 0 && !address.ip().is_unspecified())
        .ok_or_else(|| {
            eprintln!("DKIM: set JUSTOBOX_DNS_SERVER to a trusted DNS resolver IP:port (for example 1.1.1.1:53).");
            "invalid DNS resolver configuration"
        })?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let name = format!("{}.", signer.dns_name());
    let result = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), lookup(&name, server)).await
    });
    let expected = super::public_key::spki(signer.key.public().as_ref());
    match result
        .unwrap_or(Err(LOOKUP_FAILED))
        .and_then(|records| record::verify(&records, &expected))
    {
        Ok(()) => {
            println!("DKIM DNS key matches {name} via {server}. This is one resolver observation, not proof of global propagation or provider acceptance.");
            Ok(())
        }
        Err(message) => {
            eprintln!("DKIM: {message}");
            Err("DKIM DNS verification failed".into())
        }
    }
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
