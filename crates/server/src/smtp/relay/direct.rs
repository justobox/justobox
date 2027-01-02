use super::transport::{self, Outcome};
use crate::{configuration, mailbox::Error, smtp::command};
use hickory_resolver::{
    config::{NameServerConfig, ResolverConfig},
    net::runtime::TokioRuntimeProvider,
    proto::rr::{DNSClass, Name, RData, Record},
    Resolver,
};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

pub(super) mod test_tls;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Queued,
    OneShot,
}

pub(super) struct Config {
    mode: Mode,
    dns: SocketAddr,
    ehlo: String,
    tls: Arc<rustls::ClientConfig>,
}

impl Config {
    pub fn load(mode: Mode) -> Result<Self, Error> {
        let ehlo = std::env::var("JUSTOBOX_DIRECT_HOSTNAME")?;
        if !ehlo.contains('.') || command::address(&format!("mail@{ehlo}")).is_none() {
            return Err("valid direct SMTP hostname required".into());
        }
        let ca =
            std::env::var_os("JUSTOBOX_DIRECT_CA_FILE").ok_or("direct SMTP CA file required")?;
        let tls = match mode {
            Mode::Queued => super::config::tls(ca.as_ref())?,
            Mode::OneShot => Arc::new(test_tls::client(super::config::roots(ca.as_ref())?)?),
        };
        Ok(Self {
            mode,
            dns: configuration::dns_resolver()?,
            ehlo,
            tls,
        })
    }

    pub fn deliver(&self, sender: &str, recipient: &str, bytes: &[u8]) -> Outcome {
        self.deliver_to(sender, recipient, bytes, transport::direct)
    }

    fn deliver_to(
        &self,
        sender: &str,
        recipient: &str,
        bytes: &[u8],
        send: impl FnOnce(
            &Arc<rustls::ClientConfig>,
            rustls::pki_types::ServerName<'static>,
            SocketAddr,
            &str,
            &str,
            &str,
            &[u8],
        ) -> Outcome,
    ) -> Outcome {
        let Some((_, domain)) = recipient.rsplit_once('@') else {
            return Outcome::Failed(550);
        };
        match self.route(domain) {
            Ok(Some((name, address))) => send(
                &self.tls, name, address, &self.ehlo, sender, recipient, bytes,
            ),
            Ok(None) => Outcome::NoMailExchange,
            Err(_) => Outcome::Retry(None),
        }
    }

    fn route(&self, domain: &str) -> Result<Option<Destination>, Error> {
        let name = Name::from_ascii(format!("{domain}."))?;
        let mut server = NameServerConfig::tcp(self.dns.ip());
        server.connections[0].port = self.dns.port();
        let config = ResolverConfig::from_name_servers(vec![server]);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), find(config, name, self.mode)).await?
        })
    }
}

type Destination = (rustls::pki_types::ServerName<'static>, SocketAddr);

async fn find(
    config: ResolverConfig,
    name: Name,
    mode: Mode,
) -> Result<Option<Destination>, Error> {
    let mut builder = Resolver::builder_with_config(config, TokioRuntimeProvider::default());
    builder.options_mut().preserve_intermediates = true;
    let resolver = builder.build()?;
    let answer = resolver.mx_lookup(name.clone()).await?;
    let exchanges = exchanges(&name, answer.answers());
    if matches!(exchanges.as_slice(), [(0, exchange)] if exchange.is_root()) {
        return Ok(None);
    }
    if exchanges.iter().any(|(_, exchange)| exchange.is_root()) {
        return Err("malformed MX result".into());
    }
    for (_, host) in exchanges.into_iter().take(4) {
        if let Ok(answer) = resolver.ipv4_lookup(host.clone()).await {
            let Some(owner) = address_owner(&host, answer.answers(), mode) else {
                continue;
            };
            if let Some(address) = public_ipv4(owner, answer.answers()) {
                if owner != &host {
                    eprintln!(
                        "Warning: send-direct is following a DNS alias for the recipient MX."
                    );
                }
                let hostname = host.to_ascii();
                let name = hostname.trim_end_matches('.').to_owned().try_into()?;
                return Ok(Some((name, (address, 25).into())));
            }
        }
    }
    Err("no public IPv4 mail server".into())
}

fn public_ipv4(owner: &Name, records: &[Record]) -> Option<Ipv4Addr> {
    records.iter().find_map(|record| match record.data {
        RData::A(address)
            if &record.name == owner && record.dns_class == DNSClass::IN && public(address.0) =>
        {
            Some(address.0)
        }
        _ => None,
    })
}

fn address_owner<'a>(host: &'a Name, records: &'a [Record], mode: Mode) -> Option<&'a Name> {
    if mode == Mode::Queued {
        return Some(host);
    }
    let mut owner = host;
    for _ in 0..=8 {
        let mut aliases = records.iter().filter_map(|record| match &record.data {
            RData::CNAME(alias) if &record.name == owner && record.dns_class == DNSClass::IN => {
                Some(&alias.0)
            }
            _ => None,
        });
        let Some(target) = aliases.next() else {
            return Some(owner);
        };
        let has_address = records.iter().any(|record| {
            &record.name == owner
                && record.dns_class == DNSClass::IN
                && matches!(record.data, RData::A(_) | RData::AAAA(_))
        });
        if target.is_root() || aliases.any(|other| other != target) || has_address {
            return None;
        }
        owner = target;
    }
    None
}

fn exchanges(name: &Name, records: &[hickory_resolver::proto::rr::Record]) -> Vec<(u16, Name)> {
    let mut exchanges: Vec<_> = records
        .iter()
        .filter_map(|record| match &record.data {
            RData::MX(mx) if &record.name == name && record.dns_class == DNSClass::IN => {
                Some((mx.preference, mx.exchange.clone()))
            }
            _ => None,
        })
        .collect();
    exchanges.sort_unstable();
    exchanges.dedup();
    exchanges
}

fn public(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !matches!(
        (a, b, c),
        (0 | 10 | 127 | 224..=255, _, _)
            | (100, 64..=127, _)
            | (169, 254, _)
            | (172, 16..=31, _)
            | (192, 0, 0 | 2)
            | (192, 88, 99)
            | (192, 168, _)
            | (198, 18 | 19, _)
            | (198, 51, 100)
            | (203, 0, 113)
    )
}

#[cfg(test)]
mod tests;
