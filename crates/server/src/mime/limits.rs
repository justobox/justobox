use super::{Unsupported, MAX_RAW_BYTES};
use mail_parser::{parsers::MessageStream, Message, PartType};

pub fn preflight(raw: &[u8]) -> Result<(), Unsupported> {
    // Lenient MIME boundaries can put a header in the middle of a physical line.
    // Every actual header value still follows a colon; inspect all bounded candidates.
    for (offset, _) in raw.iter().enumerate().filter(|(_, byte)| **byte == b':') {
        let mut stream = MessageStream::new(&raw[offset + 1..]);
        let value = stream.parse_content_type();
        if value.as_content_type().is_some_and(|ct| {
            ct.ctype() == "message" || (ct.ctype() == "multipart" && ct.subtype() == Some("digest"))
        }) {
            return Err(Unsupported);
        }
    }
    Ok(())
}

pub fn validate(message: &Message<'_>) -> Result<(), Unsupported> {
    let mut pending = vec![(message, 0, 0)];
    let mut count = 0;
    let mut decoded = 0;
    while let Some((message, index, depth)) = pending.pop() {
        if depth > 8 {
            return Err(Unsupported);
        }
        let part = message.parts.get(index).ok_or(Unsupported)?;
        count += 1;
        decoded += part.len();
        if part.is_encoding_problem || count > 64 || decoded > MAX_RAW_BYTES {
            return Err(Unsupported);
        }
        match &part.body {
            PartType::Message(nested) => pending.push((nested, 0, depth + 1)),
            PartType::Multipart(children) => {
                pending.extend(children.iter().map(|id| (message, *id as usize, depth + 1)));
            }
            _ => (),
        }
    }
    Ok(())
}
