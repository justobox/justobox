mod attached_mime;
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cc: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bcc: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    attachment_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    discard_attachment_ids: Vec<String>,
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

pub(super) enum OutboundScope<'a> {
    Disabled,
    Sender(&'a str),
    Domain(&'a str),
}

impl OutboundScope<'_> {
    fn allows(&self, address: &str) -> bool {
        match self {
            Self::Disabled => false,
            Self::Sender(sender) => address == *sender,
            Self::Domain(domain) => address
                .rsplit_once('@')
                .is_some_and(|(_, sender_domain)| sender_domain.eq_ignore_ascii_case(domain)),
        }
    }
}

fn outbound_scope<'a>(
    sender: Option<&'a str>,
    domain: Result<Option<&'a str>, ()>,
) -> OutboundScope<'a> {
    match domain {
        Ok(Some(domain)) => OutboundScope::Domain(domain),
        Ok(None) => sender.map_or(OutboundScope::Disabled, OutboundScope::Sender),
        Err(()) => OutboundScope::Disabled,
    }
}

pub fn browser_readiness(session: &str) -> Result<Readiness, BrowserError> {
    let outbound_sender = crate::configuration::outbound_sender().ok();
    let outbound_domain = crate::configuration::outbound_domain();
    let outbound = outbound_scope(
        outbound_sender.as_deref(),
        outbound_domain
            .as_ref()
            .map(Option::as_deref)
            .map_err(|_| ()),
    );
    repository::session_readiness(session, &outbound)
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
    QueueFull,
    AttachmentUnavailable,
    MessageTooLarge,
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

#[derive(Debug)]
pub enum CompositionError {
    Invalid,
    TooManyRecipients { limit: usize },
}

impl Composition {
    pub fn parse(body: &[u8]) -> Result<Self, CompositionError> {
        let composition: Self =
            serde_json::from_slice(body).map_err(|_| CompositionError::Invalid)?;
        if composition.envelope().count() > MAX_COMPOSE_RECIPIENTS {
            return Err(CompositionError::TooManyRecipients {
                limit: MAX_COMPOSE_RECIPIENTS,
            });
        }
        composition.validated().ok_or(CompositionError::Invalid)
    }

    pub(crate) fn single(recipient: String, subject: String, message: String) -> Option<Self> {
        Self {
            tenant_id: String::new(),
            account_id: String::new(),
            recipients: vec![recipient],
            cc: Vec::new(),
            bcc: Vec::new(),
            attachment_ids: Vec::new(),
            discard_attachment_ids: Vec::new(),
            subject,
            message,
        }
        .validated()
    }

    pub(crate) fn recipient(&self) -> &str {
        &self.recipients[0]
    }

    fn validated(mut self) -> Option<Self> {
        let count = self.envelope().count();
        if count == 0
            || self.subject.len() > 256
            || self.subject.chars().any(char::is_control)
            || self.message.len() > 65_536
            || self.message.contains('\0')
            || !crate::attachments::valid_selection(&self.attachment_ids)
            || !crate::attachments::valid_discard(
                &self.attachment_ids,
                &self.discard_attachment_ids,
            )
        {
            return None;
        }
        let mut seen = BTreeSet::new();
        for group in [&mut self.recipients, &mut self.cc, &mut self.bcc] {
            *group = group
                .iter()
                .map(|address| crate::smtp::normalize_address(address.trim()))
                .collect::<Option<BTreeSet<_>>>()?
                .into_iter()
                .filter(|address| seen.insert(address.clone()))
                .collect();
        }
        let visible_headers_fit = [&self.recipients, &self.cc]
            .into_iter()
            .all(|group| group.iter().map(|address| address.len() + 2).sum::<usize>() <= 994);
        visible_headers_fit.then_some(self)
    }

    fn envelope(&self) -> impl Iterator<Item = &String> {
        self.recipients.iter().chain(&self.cc).chain(&self.bcc)
    }

    fn matches_account(&self, tenant: i64, account: i64) -> bool {
        self.tenant_id == tenant.to_string() && self.account_id == account.to_string()
    }

    pub fn send(&self, session: &str, key: &str) -> Result<Outcome, BrowserError> {
        let canonical = serde_json::to_vec(self).map_err(|_| BrowserError::Unavailable)?;
        let fingerprint = ring::digest::digest(&ring::digest::SHA256, &canonical);
        let outbound_sender = crate::configuration::outbound_sender().ok();
        let outbound_domain = crate::configuration::outbound_domain();
        let outbound = outbound_scope(
            outbound_sender.as_deref(),
            outbound_domain
                .as_ref()
                .map(Option::as_deref)
                .map_err(|_| ()),
        );
        repository::send(self, session, key, fingerprint.as_ref(), &outbound)
    }

    pub(crate) fn render_message(&self, sender: &str) -> Result<String, &'static str> {
        self.render_with_files(sender, &[])
    }

    fn render_with_files(
        &self,
        sender: &str,
        files: &[crate::attachments::File],
    ) -> Result<String, &'static str> {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "Check the system clock.")?
            .as_secs();
        let timestamp = i64::try_from(seconds).map_err(|_| "Check the system clock.")?;
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| "Message ID randomness unavailable.")?;
        let date = mail_parser::DateTime::from_timestamp(timestamp).to_rfc822();
        let message_id = format!("{:032x}", u128::from_be_bytes(random));
        if files.is_empty() {
            return Ok(self.mime(sender, &date, &message_id));
        }
        let mut message = self.headers(sender, &date, &message_id);
        attached_mime::append(&mut message, &message_id, &self.message, files);
        Ok(message)
    }

    pub(crate) fn mime(&self, sender: &str, date: &str, message_id: &str) -> String {
        let mut message = self.headers(sender, date, message_id);
        attached_mime::text(&mut message, &self.message);
        message
    }

    fn headers(&self, sender: &str, date: &str, message_id: &str) -> String {
        let domain = sender.split_once('@').expect("validated sender").1;
        let mut message =
            format!("From: {sender}\r\nDate: {date}\r\nMessage-ID: <{message_id}@{domain}>\r\n");
        for (header, addresses) in [("To", &self.recipients), ("Cc", &self.cc)] {
            if !addresses.is_empty() {
                let _ = write!(message, "{header}: {}\r\n", addresses.join(", "));
            }
        }
        if self.recipients.is_empty() && self.cc.is_empty() {
            message.push_str("To: undisclosed-recipients:;\r\n");
        }
        message.push_str("Subject:");
        for (index, word) in encoded_subject(&self.subject).enumerate() {
            if index > 0 {
                message.push_str("\r\n");
            }
            let _ = write!(message, " =?UTF-8?B?{word}?=");
        }
        message.push_str("\r\nMIME-Version: 1.0\r\n");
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

const MAX_COMPOSE_RECIPIENTS: usize = 40;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Readiness {
    tenant_id: String,
    account_id: String,
    pub external_queue_enabled: bool,
    max_recipients: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<crate::attachments::Limits>,
    queue: QueueStatus,
}

const MAX_PENDING_MESSAGES: i64 = 100;
const MAX_PENDING_BYTES: i64 = 100 * 1024 * 1024;
pub(crate) const WORKER_RECENT_SECONDS: i32 = 120;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct QueueUsage {
    pending_messages: i64,
    pending_bytes: i64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct QueueActivity {
    oldest_pending_seconds: Option<i64>,
    retrying_recipients: i64,
    worker_recently_active: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QueueStatus {
    #[serde(flatten)]
    usage: QueueUsage,
    #[serde(flatten)]
    activity: QueueActivity,
    max_pending_messages: i64,
    max_pending_bytes: i64,
}

fn readiness(
    tenant: i64,
    account: i64,
    address: &str,
    outbound: &OutboundScope<'_>,
    queue: (QueueUsage, QueueActivity),
) -> Readiness {
    Readiness {
        tenant_id: tenant.to_string(),
        account_id: account.to_string(),
        external_queue_enabled: outbound.allows(address),
        max_recipients: MAX_COMPOSE_RECIPIENTS,
        attachments: crate::attachments::limits(),
        queue: QueueStatus {
            usage: queue.0,
            activity: queue.1,
            max_pending_messages: MAX_PENDING_MESSAGES,
            max_pending_bytes: MAX_PENDING_BYTES,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SENDER: &str = "sender@example.test";

    #[test]
    fn mixed_recipient_roles_keep_blind_addresses_out_of_mime() {
        let request = br#"{"tenantId":"1","accountId":"2","recipients":["to@example.test"],"cc":["cc@example.test","to@example.test"],"bcc":["blind@example.test"],"subject":"Hello","message":"Hello"}"#;

        let composition = Composition::parse(request).unwrap();
        let mime = composition.mime(SENDER, "date", "id");

        assert!(mime.contains("\r\nTo: to@example.test\r\nCc: cc@example.test\r\n"));
        assert!(!mime.contains("blind@example.test"));
    }

    #[test]
    fn blind_only_send_routes_without_a_visible_address() {
        let request = br#"{"tenantId":"1","accountId":"2","recipients":[],"bcc":["blind@example.test"],"subject":"Hello","message":"Hello"}"#;

        let composition = Composition::parse(request).unwrap();
        let mime = composition.mime(SENDER, "date", "id");

        assert_eq!(
            composition.envelope().collect::<Vec<_>>(),
            ["blind@example.test"]
        );
        assert!(mime.contains("\r\nTo: undisclosed-recipients:;\r\n"));
        assert!(!mime.contains("blind@example.test"));
    }

    #[test]
    fn changing_attachment_order_changes_the_canonical_send_intent() {
        let request = br#"{"tenantId":"1","accountId":"2","recipients":["recipient@example.test"],"subject":"Hello","message":"Hello","attachmentIds":["11111111111111111111111111111111","22222222222222222222222222222222"]}"#;
        let reversed = br#"{"tenantId":"1","accountId":"2","recipients":["recipient@example.test"],"subject":"Hello","message":"Hello","attachmentIds":["22222222222222222222222222222222","11111111111111111111111111111111"]}"#;

        let first = serde_json::to_vec(&Composition::parse(request).unwrap()).unwrap();
        let second = serde_json::to_vec(&Composition::parse(reversed).unwrap()).unwrap();

        assert_ne!(first, second);
    }

    #[test]
    fn changing_a_recipient_role_changes_the_canonical_send_intent() {
        let visible = br#"{"tenantId":"1","accountId":"2","recipients":["recipient@example.test"],"subject":"Hello","message":"Hello"}"#;
        let blind = br#"{"tenantId":"1","accountId":"2","recipients":[],"bcc":["recipient@example.test"],"subject":"Hello","message":"Hello"}"#;

        let canonical =
            |request: &[u8]| serde_json::to_vec(&Composition::parse(request).unwrap()).unwrap();

        assert_eq!(canonical(visible), visible);
        assert_ne!(canonical(visible), canonical(blind));
    }

    #[test]
    fn configured_domain_enables_queueing_for_other_accounts_on_that_domain() {
        let status = readiness(
            1,
            2,
            "other@example.test",
            &OutboundScope::Domain("EXAMPLE.TEST"),
            Default::default(),
        );

        assert!(status.external_queue_enabled);
    }

    #[test]
    fn configured_sender_can_queue_external_mail() {
        let status = readiness(
            1,
            1,
            SENDER,
            &OutboundScope::Sender(SENDER),
            Default::default(),
        );

        assert!(status.external_queue_enabled);
    }

    #[test]
    fn configured_domain_does_not_authorize_subdomains() {
        let status = readiness(
            1,
            2,
            "other@sub.example.test",
            &OutboundScope::Domain("example.test"),
            Default::default(),
        );

        assert!(!status.external_queue_enabled);
    }

    #[test]
    fn invalid_domain_disables_external_queueing_without_using_legacy_sender() {
        let outbound = outbound_scope(Some(SENDER), Err(()));
        let status = readiness(1, 1, SENDER, &outbound, Default::default());

        assert!(!status.external_queue_enabled);
    }

    #[test]
    fn another_account_cannot_use_the_configured_senders_queue() {
        let status = readiness(
            1,
            2,
            "other@example.test",
            &OutboundScope::Sender(SENDER),
            Default::default(),
        );

        assert!(!status.external_queue_enabled);
    }

    #[test]
    fn without_a_configured_sender_external_queueing_is_unavailable() {
        let status = readiness(1, 1, SENDER, &OutboundScope::Disabled, Default::default());

        assert!(!status.external_queue_enabled);
    }

    #[test]
    fn compose_readiness_publishes_the_limits_enforced_when_sending() {
        let status = readiness(
            1,
            1,
            SENDER,
            &OutboundScope::Sender(SENDER),
            Default::default(),
        );

        let response = serde_json::to_value(status).unwrap();

        assert_eq!(response["maxRecipients"], MAX_COMPOSE_RECIPIENTS);
        assert_eq!(
            response["queue"]["maxPendingMessages"],
            MAX_PENDING_MESSAGES
        );
        assert_eq!(response["queue"]["maxPendingBytes"], MAX_PENDING_BYTES);
    }
}
