use crate::mailbox::{MAX_MAILBOX_ADDRESS_BYTES, MAX_MESSAGE_BYTES};

const MAX_LOCAL_PART_BYTES: usize = 64;
const MAX_DOMAIN_LABEL_BYTES: usize = 63;

pub fn path<'a>(argument: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let start = argument.get(..prefix.len())?;
    if !start.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let tail = argument.get(prefix.len()..)?.strip_prefix('<')?;
    let (address, parameters) = tail.split_once('>')?;
    if !parameters.is_empty() && !parameters.starts_with(' ') {
        return None;
    }
    Some((address, parameters.trim()))
}

pub fn address(value: &str) -> Option<String> {
    let (local, domain) = value.split_once('@')?;
    if local.is_empty()
        || local.len() > MAX_LOCAL_PART_BYTES
        || value.len() > MAX_MAILBOX_ADDRESS_BYTES
    {
        return None;
    }
    if local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return None;
    }
    if !local
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_`{|}~".contains(&byte))
    {
        return None;
    }
    if domain.is_empty() || !domain.split('.').all(domain_label) {
        return None;
    }
    Some(format!("{local}@{}", domain.to_ascii_lowercase()))
}

fn domain_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_DOMAIN_LABEL_BYTES
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

pub fn mail(argument: &str) -> Result<(), &'static str> {
    let (sender, parameters) = path(argument, "FROM:").ok_or("501 Invalid reverse path\r\n")?;
    if !sender.is_empty() && address(sender).is_none() {
        return Err("501 Invalid sender\r\n");
    }
    if parameters.is_empty() {
        return Ok(());
    }
    let (key, value) = parameters
        .split_once('=')
        .ok_or("555 Unsupported MAIL parameter\r\n")?;
    if !key.eq_ignore_ascii_case("SIZE") {
        return Err("555 Unsupported MAIL parameter\r\n");
    }
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("501 Invalid size\r\n");
    }
    let size = value.parse::<u64>().unwrap_or(u64::MAX);
    if size > MAX_MESSAGE_BYTES as u64 {
        return Err("552 Message too large\r\n");
    }
    Ok(())
}
