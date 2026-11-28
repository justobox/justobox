mod repository;
pub mod sent;

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt::Write};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Composition {
    tenant_id: String,
    account_id: String,
    recipients: Vec<String>,
    subject: String,
    message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub local: i32,
    pub queued: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_id: Option<String>,
}

pub enum BrowserError {
    Unauthorized,
    Conflict,
    AccountChanged,
    OutboundDisabled,
    RecipientUnavailable,
    Unavailable,
}

impl From<crate::mailbox::Error> for BrowserError {
    fn from(_: crate::mailbox::Error) -> Self {
        Self::Unavailable
    }
}

impl From<postgres::Error> for BrowserError {
    fn from(_: postgres::Error) -> Self {
        Self::Unavailable
    }
}

impl Composition {
    pub fn parse(body: &[u8]) -> Option<Self> {
        let mut composition: Self = serde_json::from_slice(body).ok()?;
        if composition.recipients.is_empty()
            || composition.recipients.len() > 40
            || composition.subject.len() > 256
            || composition.subject.chars().any(char::is_control)
            || composition.message.len() > 65_536
            || composition.message.contains('\0')
        {
            return None;
        }
        composition.recipients = composition
            .recipients
            .iter()
            .map(|address| crate::smtp::normalize_address(address.trim()))
            .collect::<Option<BTreeSet<_>>>()?
            .into_iter()
            .collect();
        if composition
            .recipients
            .iter()
            .map(|address| address.len() + 2)
            .sum::<usize>()
            > 994
        {
            return None;
        }
        Some(composition)
    }

    fn matches_account(&self, tenant: i64, account: i64) -> bool {
        self.tenant_id == tenant.to_string() && self.account_id == account.to_string()
    }

    pub fn send(&self, session: &str, key: &str) -> Result<Outcome, BrowserError> {
        let canonical = serde_json::to_vec(self).map_err(|_| BrowserError::Unavailable)?;
        let fingerprint = ring::digest::digest(&ring::digest::SHA256, &canonical);
        let outbound_sender = crate::configuration::outbound_sender().ok();
        repository::send(
            self,
            session,
            key,
            fingerprint.as_ref(),
            outbound_sender.as_deref(),
        )
    }

    fn mime(&self, sender: &str, date: &str, message_id: &str) -> String {
        let domain = sender.split_once('@').expect("validated sender").1;
        let mut message = format!(
            "From: {sender}\r\nDate: {date}\r\nMessage-ID: <{message_id}@{domain}>\r\nTo: {}\r\nSubject:",
            self.recipients.join(", ")
        );
        for (index, word) in encoded_subject(&self.subject).enumerate() {
            if index > 0 {
                message.push_str("\r\n");
            }
            let _ = write!(message, " =?UTF-8?B?{word}?=");
        }
        message.push_str("\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n");
        let body = self
            .message
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .replace('\n', "\r\n");
        for line in body.as_bytes().chunks(57) {
            message.push_str(&STANDARD.encode(line));
            message.push_str("\r\n");
        }
        message
    }
}

fn encoded_subject(mut subject: &str) -> impl Iterator<Item = String> + '_ {
    std::iter::from_fn(move || {
        if subject.is_empty() {
            return None;
        }
        let mut end = subject.len().min(36);
        while !subject.is_char_boundary(end) {
            end -= 1;
        }
        let (word, rest) = subject.split_at(end);
        subject = rest;
        Some(STANDARD.encode(word))
    })
}

pub(crate) use repository::accept_smtp;
