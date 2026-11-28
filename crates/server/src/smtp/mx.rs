use crate::{configuration, mailbox::Error};
use hickory_resolver::{
    config::{NameServerConfig, ResolverConfig},
    net::runtime::TokioRuntimeProvider,
    proto::rr::{DNSClass, Name, RData},
    Resolver,
};
use std::time::Duration;

/// Print explicit MX records without opening an SMTP connection.
pub fn check(domain: &str) -> Result<(), Error> {
    let mut name = Name::from_ascii(domain)?;
    if name.is_root() {
        return Err("recipient domain required".into());
    }
    name.set_fqdn(true);
    let server = configuration::dns_resolver()?;
    let mut nameserver = NameServerConfig::tcp(server.ip());
    nameserver.connections[0].port = server.port();
    let config = ResolverConfig::from_name_servers(vec![nameserver]);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let routes = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let resolver =
                Resolver::builder_with_config(config, TokioRuntimeProvider::default()).build()?;
            let answer = resolver.mx_lookup(name.clone()).await?;
            let mut routes: Vec<_> = answer
                .answers()
                .iter()
                .filter_map(|record| match &record.data {
                    RData::MX(mx) if record.name == name && record.dns_class == DNSClass::IN => {
                        Some((mx.preference, mx.exchange.clone()))
                    }
                    _ => None,
                })
                .collect();
            routes.sort_unstable();
            routes.dedup();
            Ok::<_, Error>(routes)
        })
        .await?
    })?;
    report(&routes)
}

fn report(routes: &[(u16, Name)]) -> Result<(), Error> {
    if routes.iter().any(|(_, exchange)| exchange.is_root()) {
        if matches!(routes, [(0, _)]) {
            eprintln!("Domain does not accept email: it publishes a null MX record.");
        } else {
            eprintln!("Malformed MX records: a root exchange must be the sole record with preference zero.");
        }
        return Err("root exchange".into());
    }
    if routes.is_empty() {
        eprintln!("No explicit MX records for the queried name; check its DNS alias target if applicable.");
        return Err("no explicit mail exchangers".into());
    }
    for (preference, exchange) in routes {
        println!("{preference} {exchange}");
    }
    Ok(())
}
