use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::HashMap;

const INVALID: &str = "DKIM TXT record is invalid or restricted; publish the unmodified dkim-record output (no test mode or signing restrictions).";

pub(super) fn verify(records: &[Vec<u8>], expected: &[u8]) -> Result<(), &'static str> {
    let record = match records {
        [] => return Err(super::MISSING),
        [record] => record,
        _ => {
            return Err(
                "Multiple TXT records; retain exactly one DKIM key record at this selector.",
            )
        }
    };
    let text = std::str::from_utf8(record).map_err(|_| INVALID)?;
    if !text.is_ascii() || text.bytes().any(|b| b.is_ascii_control() && b != b'\t') {
        return Err(INVALID);
    }
    let tags = tags(text)?;
    if tags.get("v").is_some_and(|v| *v != "DKIM1")
        || tags.get("k").is_some_and(|v| *v != "rsa")
        || !allows(&tags, "h", "sha256")
        || !(allows(&tags, "s", "email") || allows(&tags, "s", "*"))
        || tags
            .get("t")
            .is_some_and(|v| v.split(':').any(|flag| flag.trim() == "y"))
    {
        return Err(INVALID);
    }
    let key = tags
        .get("p")
        .ok_or(INVALID)?
        .split_ascii_whitespace()
        .collect::<String>();
    if key.is_empty() {
        return Err(INVALID);
    }
    let key = STANDARD.decode(key).map_err(|_| INVALID)?;
    if key != expected {
        return Err("Published DKIM key does not match; check selector/key configuration or publish dkim-record output, then wait for caches and retry.");
    }
    Ok(())
}

fn tags(text: &str) -> Result<HashMap<&str, &str>, &'static str> {
    let mut tags = HashMap::new();
    let text = text.trim();
    for (index, field) in text
        .strip_suffix(';')
        .unwrap_or(text)
        .split(';')
        .enumerate()
    {
        let (name, value) = field.trim().split_once('=').ok_or(INVALID)?;
        let name = name.trim();
        if !name.starts_with(|c: char| c.is_ascii_alphabetic())
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || (name == "v" && index != 0)
            || (matches!(name, "h" | "s" | "t") && !valid_list(name, value))
            || tags.insert(name, value.trim()).is_some()
        {
            return Err(INVALID);
        }
    }
    Ok(tags)
}

fn valid_list(name: &str, value: &str) -> bool {
    value.split(':').map(str::trim).all(|word| {
        (name == "s" && word == "*")
            || (word.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && word
                    .as_bytes()
                    .last()
                    .is_some_and(u8::is_ascii_alphanumeric)
                && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
    })
}

fn allows(tags: &HashMap<&str, &str>, name: &str, expected: &str) -> bool {
    tags.get(name)
        .is_none_or(|value| value.split(':').any(|part| part.trim() == expected))
}
