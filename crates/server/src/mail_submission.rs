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
    #[serde(flatten)]
    undo: Option<UndoWindow>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UndoWindow {
    undo_until: String,
    undo_remaining_ms: i32,
}

pub fn undo(session: &str, id: i64) -> Result<Option<Vec<sent::SentRecipient>>, BrowserError> {
    repository::undo(session, id)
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
        serde_json::from_slice::<Self>(body).ok()?.validated()
    }

    pub(crate) fn single(recipient: String, subject: String, message: String) -> Option<Self> {
        Self {
            tenant_id: String::new(),
            account_id: String::new(),
            recipients: vec![recipient],
            subject,
            message,
        }
        .validated()
    }

    pub(crate) fn recipient(&self) -> &str {
        &self.recipients[0]
    }

    fn validated(mut self) -> Option<Self> {
        if self.recipients.is_empty()
            || self.recipients.len() > 40
            || self.subject.len() > 256
            || self.subject.chars().any(char::is_control)
            || self.message.len() > 65_536
            || self.message.contains('\0')
        {
            return None;
        }
        self.recipients = self
            .recipients
            .iter()
            .map(|address| crate::smtp::normalize_address(address.trim()))
            .collect::<Option<BTreeSet<_>>>()?
            .into_iter()
            .collect();
        if self
            .recipients
            .iter()
            .map(|address| address.len() + 2)
            .sum::<usize>()
            > 994
        {
            return None;
        }
        Some(self)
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

    pub(crate) fn mime(&self, sender: &str, date: &str, message_id: &str) -> String {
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
