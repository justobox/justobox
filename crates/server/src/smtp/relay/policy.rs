// Deliberately strict initial submission subset: one bare From address,
// only Subject may fold. Reject Sender, Resent-* and Bcc. Preserve immutable MIME.
pub(super) fn allowed(sender: &str, recipient: &str, bytes: &[u8]) -> bool {
    if super::super::command::address(recipient).as_deref() != Some(recipient)
        || bytes.len() > crate::mailbox::MAX_MESSAGE_BYTES
        || !valid_lines(bytes)
    {
        return false;
    }
    let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    if end > 16384 {
        return false;
    }
    let Ok(headers) = std::str::from_utf8(&bytes[..end]) else {
        return false;
    };
    allowed_headers(sender, headers)
}

fn allowed_headers(sender: &str, headers: &str) -> bool {
    let mut from = 0;
    let mut in_subject = false;
    for line in headers.split("\r\n") {
        if in_subject && line.starts_with([' ', '\t']) {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return false;
        };
        let name = name.to_ascii_lowercase();
        in_subject = name == "subject";
        if name == "from" {
            if value.trim() != sender {
                return false;
            }
            from += 1;
        }
        if name == "bcc"
            || name == "sender"
            || name.starts_with("resent-")
            || name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
    }
    from == 1
}

fn valid_lines(bytes: &[u8]) -> bool {
    bytes.ends_with(b"\r\n")
        && bytes.split_inclusive(|b| *b == b'\n').all(|line| {
            line.len() <= 1000
                && line.ends_with(b"\r\n")
                && line[..line.len() - 2]
                    .iter()
                    .all(|b| b.is_ascii_graphic() || matches!(b, b' ' | b'\t'))
        })
}
