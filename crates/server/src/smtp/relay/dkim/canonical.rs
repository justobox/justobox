use crate::mailbox::Error;

// The relay policy already enforces ASCII, CRLF, Subject-only folding and 16 KiB.
// Bound the generated h= list separately, and leave mutable transit fields out.
pub(super) fn headers(bytes: &[u8]) -> Result<(String, Vec<u8>), Error> {
    let text = std::str::from_utf8(bytes)?;
    if text.split("\r\n").count() > 128 {
        return Err("too many DKIM headers".into());
    }
    let mut names = Vec::new();
    let mut input = Vec::new();
    let unfolded = text.replace("\r\n ", " ").replace("\r\n\t", "\t");
    for line in unfolded.rsplit("\r\n") {
        let (name, _) = line.split_once(':').ok_or("invalid DKIM header")?;
        if name.len() > 64 {
            return Err("DKIM header name too long".into());
        }
        let name = name.to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "received" | "return-path" | "authentication-results" | "dkim-signature"
        ) {
            continue;
        }
        names.push(name);
        input.extend_from_slice(header(line).as_bytes());
        input.extend_from_slice(b"\r\n");
    }
    // Extra occurrences in h= sign the absence of additional fields. This
    // prevents an intermediary adding another From/Subject/etc. to signed mail.
    let absent = oversigned(&names);
    names.extend(absent);
    Ok((names.join(":\r\n "), input))
}

fn oversigned(names: &[String]) -> Vec<String> {
    let mut absent = names.to_vec();
    absent.extend(
        [
            "from",
            "to",
            "cc",
            "subject",
            "date",
            "message-id",
            "reply-to",
            "sender",
            "bcc",
            "mime-version",
            "content-type",
            "content-transfer-encoding",
        ]
        .map(String::from),
    );
    absent.sort();
    absent.dedup();
    absent
}

pub(super) fn header(line: &str) -> String {
    let (name, value) = line.split_once(':').expect("validated header");
    // Unfold first; then compress SP/HTAB and trim whitespace around the value.
    let unfolded = value.replace("\r\n", "");
    let value = unfolded
        .split([' ', '\t'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    format!("{}:{value}", name.to_ascii_lowercase())
}

pub(super) fn body(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();
    while end >= 2 && &bytes[end - 2..end] == b"\r\n" {
        end -= 2;
    }
    if end == 0 {
        b"\r\n"
    } else {
        &bytes[..end + 2]
    }
}
