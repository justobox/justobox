//! Bounded derivatives of immutable raw mail. Body views expose only escaped text.
mod limits;

use mail_parser::{
    decoders::{base64::base64_decode, quoted_printable::quoted_printable_decode},
    Encoding, Message, MessageParser, MimeHeaders, PartType,
};
use serde::Serialize;

pub const MAX_RAW_BYTES: usize = crate::mailbox::MAX_MESSAGE_BYTES;
pub const MAX_TEXT_BYTES: usize = 128 * 1024;

#[derive(Debug)]
pub struct Unsupported;

#[derive(Serialize)]
pub struct MessageBody {
    subject: Option<String>,
    text: String,
    html: String,
    attachments: Vec<Attachment>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    id: String,
    name: Option<String>,
    size: usize,
    download_url: String,
}

pub struct Content<'a> {
    message: Message<'a>,
}

impl<'a> Content<'a> {
    pub fn parse(raw: &'a [u8]) -> Result<Self, Unsupported> {
        // Bound allocations and possible nesting before entering the best-effort parser.
        if raw.len() > MAX_RAW_BYTES
            || raw.split(|b| *b == b'\n').count() > MAX_RAW_BYTES.div_ceil(76) + 4096
            || raw.iter().filter(|byte| **byte == b':').count() > 256
        {
            return Err(Unsupported);
        }
        limits::preflight(raw)?;
        let message = MessageParser::default().parse(raw).ok_or(Unsupported)?;
        limits::validate(&message)?;
        Ok(Self { message })
    }

    pub fn body(&self, id: i64) -> Result<MessageBody, Unsupported> {
        let text = self.text()?;
        let attachments = self.attachments("/messages", id)?;
        Ok(MessageBody {
            subject: self.message.subject().map(str::to_owned),
            html: escaped_html(&text),
            text,
            attachments,
        })
    }

    pub fn attachments(&self, directory: &str, id: i64) -> Result<Vec<Attachment>, Unsupported> {
        self.message
            .attachments
            .iter()
            .map(|part| {
                let data = self.attachment(*part)?;
                let name = self.message.parts[*part as usize]
                    .attachment_name()
                    .map(|name| {
                        name.chars()
                            .filter(|ch| !ch.is_control())
                            .take(255)
                            .collect::<String>()
                    });
                Ok(Attachment {
                    id: part.to_string(),
                    name,
                    size: data.len(),
                    download_url: format!("{directory}/{id}/attachments/{part}"),
                })
            })
            .collect()
    }

    pub(crate) fn has_files(&self) -> bool {
        !self.message.attachments.is_empty()
    }

    fn text(&self) -> Result<String, Unsupported> {
        let mut text = String::new();
        for index in 0..self.message.text_body_count() {
            let part = self.message.body_text(index).ok_or(Unsupported)?;
            if text.len() + part.len() > MAX_TEXT_BYTES {
                return Err(Unsupported);
            }
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&part);
        }
        if text.len() > MAX_TEXT_BYTES {
            return Err(Unsupported);
        }
        Ok(text)
    }

    pub fn attachment(&self, id: u32) -> Result<Vec<u8>, Unsupported> {
        if !self.message.attachments.contains(&id) {
            return Err(Unsupported);
        }
        let part = self.message.parts.get(id as usize).ok_or(Unsupported)?;
        if matches!(part.body, PartType::Text(_) | PartType::Html(_)) {
            // The parser transcodes text to UTF-8; downloads must retain original octets.
            let raw = self
                .message
                .raw_message
                .get(part.offset_body as usize..part.offset_end as usize)
                .ok_or(Unsupported)?;
            match part.encoding {
                Encoding::None => Ok(raw.to_vec()),
                Encoding::Base64 => base64_decode(raw).ok_or(Unsupported),
                Encoding::QuotedPrintable => quoted_printable_decode(raw).ok_or(Unsupported),
            }
        } else {
            Ok(part.contents().to_vec())
        }
    }

    pub fn has_attachment(&self, id: u32) -> bool {
        self.message.attachments.contains(&id)
    }
}

fn escaped_html(text: &str) -> String {
    let mut html = String::from("<pre>");
    for ch in text.chars() {
        match ch {
            '&' => html.push_str("&amp;"),
            '<' => html.push_str("&lt;"),
            '>' => html.push_str("&gt;"),
            '"' => html.push_str("&quot;"),
            '\'' => html.push_str("&#39;"),
            _ => html.push(ch),
        }
    }
    html.push_str("</pre>");
    html
}
