//! Operator commands for the managed DKIM store. They print recovery guidance and
//! never print private bytes, store paths or untrusted DNS data.
use super::store::{self, Located};
use crate::{configuration, mailbox::Error};

pub fn prepare(selector: &str) -> Result<(), Error> {
    let command = || operator().and_then(|located| store::prepare(&located, selector));
    report(command().map(|generation| {
        println!("{}", generation.record.as_deref().unwrap_or_default());
        println!(
            "Prepared DKIM key for selector {} (generation {}). Signing is unchanged until activation.",
            generation.selector, generation.id
        );
        println!(
            "Next: publish the record above, then run dkim-check {} and dkim-activate {} with JUSTOBOX_DNS_SERVER listing {} independent resolvers.",
            generation.selector,
            generation.selector,
            store::REQUIRED_RESOLVERS
        );
    }))
}

pub fn check(selector: &str) -> Result<(), Error> {
    report(checking(selector).map(|generation| {
        println!(
            "DKIM DNS key for selector {} matches; {} of {} independent resolvers have confirmed it. This does not prove global propagation.",
            generation.selector,
            generation.resolvers,
            store::REQUIRED_RESOLVERS
        );
    }))
}

pub fn activate(selector: &str) -> Result<(), Error> {
    let command = || {
        let located = operator()?;
        store::activate(&located, selector, &configuration::dns_resolvers()?)
    };
    report(command().map(|status| {
        println!(
            "DKIM signing now uses selector {selector}; the worker adopts it before its next delivery attempt."
        );
        if let Some(previous) = status.previous.as_deref().and_then(|id| {
            status
                .generations
                .iter()
                .find(|generation| generation.id == id)
        }) {
            println!(
                "The previous selector {} keeps its key and DNS record; keep that record published while queued or relayed mail may still be verified, then run dkim-retire {}.",
                previous.selector, previous.selector
            );
        }
    }))
}

pub fn retire(selector: &str) -> Result<(), Error> {
    let command = || operator().and_then(|located| store::retire(&located, selector));
    report(command().map(|()| {
        println!(
            "Selector {selector} is retired locally. Its key file and DNS record are kept: remove that DNS record only after the relay operator confirms no in-flight mail still relies on it."
        );
    }))
}

pub fn record(selector: &str) -> Result<(), Error> {
    let located = operator()?;
    let record = store::status(&located)?
        .generations
        .into_iter()
        .find(|generation| generation.selector == selector)
        .and_then(|generation| generation.record)
        .ok_or("DKIM selector not found")?;
    print!("{record}");
    Ok(())
}

pub fn status() -> Result<(), Error> {
    report(
        operator()
            .and_then(|located| store::status(&located))
            .map(|status| {
                println!(
                    "DKIM keys for domain {}; signing selector: {}",
                    status.domain,
                    status.active_selector.as_deref().unwrap_or("none")
                );
                for generation in status.generations {
                    println!(
                        "{}  {}  {}  {}  resolvers={}",
                        generation.id,
                        generation.selector,
                        generation.state,
                        &generation.fingerprint[..16],
                        generation.resolvers
                    );
                }
            }),
    )
}

fn checking(selector: &str) -> Result<super::store::Generation, Error> {
    let located = operator()?;
    store::check(&located, selector, &configuration::dns_resolvers()?)
}

fn operator() -> Result<Located, Error> {
    if configuration::Dkim::load()?.is_some() {
        return Err(
            "use either JUSTOBOX_DKIM_GENERATIONS or JUSTOBOX_DKIM_SELECTOR with JUSTOBOX_DKIM_KEY_FILE, not both"
                .into(),
        );
    }
    Located::at(
        &configuration::outbound_sender()?,
        &configuration::DkimStore::root()?,
    )
}

fn report<T>(result: Result<T, Error>) -> Result<(), Error> {
    result
        .map(|_| ())
        .inspect_err(|error| eprintln!("DKIM: {error}."))
}
