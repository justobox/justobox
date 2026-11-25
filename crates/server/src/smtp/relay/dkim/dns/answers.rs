use hickory_resolver::proto::rr::{DNSClass, Name, RData, Record};

const INVALID_CHAIN: &str =
    "Invalid DKIM DNS alias chain; check the selector's CNAME and TXT records.";

pub(super) fn records(name: &str, answers: &[Record]) -> Result<Vec<Vec<u8>>, &'static str> {
    let name = Name::from_ascii(name).map_err(|_| INVALID_CHAIN)?;
    let target = target(name, answers)?;
    let mut records = Vec::new();
    for answer in answers
        .iter()
        .filter(|rr| rr.name == target && rr.dns_class == DNSClass::IN)
    {
        if let RData::TXT(txt) = &answer.data {
            let size: usize = txt.txt_data.iter().map(|part| part.len()).sum();
            if size > 4096 || records.len() == 16 {
                return Err("DKIM DNS response exceeds limits; publish one bounded TXT record.");
            }
            records.push(txt.txt_data.concat());
        }
    }
    Ok(records)
}

fn target(mut name: Name, answers: &[Record]) -> Result<Name, &'static str> {
    let mut visited = std::collections::HashSet::new();
    for _ in 0..16 {
        if !visited.insert(name.clone()) {
            return Err(INVALID_CHAIN);
        }
        let mut aliases = answers.iter().filter_map(|rr| match &rr.data {
            RData::CNAME(alias) if rr.name == name && rr.dns_class == DNSClass::IN => {
                Some(&alias.0)
            }
            _ => None,
        });
        let Some(next) = aliases.next() else {
            return Ok(name);
        };
        if aliases.next().is_some()
            || answers.iter().any(|rr| {
                rr.name == name && rr.dns_class == DNSClass::IN && matches!(rr.data, RData::TXT(_))
            })
        {
            return Err(INVALID_CHAIN);
        }
        name = next.clone();
    }
    Err(INVALID_CHAIN)
}
