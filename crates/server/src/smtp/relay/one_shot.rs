use super::{direct, dkim, policy, signed, transport::Outcome};
use crate::{configuration, mail_submission::Composition, smtp::normalize_address};
use std::{io::Read, time::SystemTime};

pub fn run(mut args: impl Iterator<Item = String>) -> Result<(), &'static str> {
    const USAGE: &str =
        "Usage: justobox-server send-direct TO SUBJECT [BODY]. Omit BODY to read it from stdin.";
    let recipient = args.next().ok_or(USAGE)?;
    let subject = args.next().ok_or(USAGE)?;
    let body = match args.next() {
        Some(body) if args.next().is_none() => body,
        Some(_) => return Err(USAGE),
        None => read_body()?,
    };
    let message = Composition::single(recipient, subject, body)
        .ok_or("Check the recipient, subject, and body. Use one address, a subject up to 256 bytes, and a body up to 65536 bytes.")?;
    let sender = configuration::outbound_sender()
        .ok()
        .and_then(|value| normalize_address(&value))
        .ok_or("Set JUSTOBOX_OUTBOUND_SENDER to a valid sender address.")?;
    attempt(&message, &sender)
}

fn read_body() -> Result<String, &'static str> {
    let mut body = String::new();
    std::io::stdin()
        .take(65_537)
        .read_to_string(&mut body)
        .map_err(|_| "Read a UTF-8 message body from stdin.")?;
    Ok(body)
}

fn attempt(message: &Composition, sender: &str) -> Result<(), &'static str> {
    let config = direct::Config::load(direct::Mode::OneShot).map_err(|_| {
        "Check JUSTOBOX_DIRECT_HOSTNAME, JUSTOBOX_DNS_SERVER, and JUSTOBOX_DIRECT_CA_FILE."
    })?;
    let signer = dkim::configured(sender)
        .map_err(|_| "Check JUSTOBOX_DKIM_SELECTOR and JUSTOBOX_DKIM_KEY_FILE.")?;
    let (date, id) = identity()?;
    let recipient = message.recipient();
    let mime = message.mime(sender, &date, &id);
    if !policy::allowed(sender, recipient, mime.as_bytes()) {
        return Err("Message failed the outbound content checks.");
    }
    let bytes = signed(signer.as_ref(), mime.as_bytes())
        .map_err(|_| "Could not sign the message with the configured DKIM key.")?;
    match config.deliver(sender, recipient, &bytes) {
        Outcome::Delivered => {
            println!("Recipient mail server accepted the message (SMTP 250).");
            Ok(())
        }
        Outcome::NoMailExchange => Err("The recipient domain publishes a null MX and does not accept mail."),
        Outcome::Failed(code) | Outcome::Retry(Some(code)) => {
            eprintln!("Recipient mail server returned SMTP status {code}.");
            Err("Delivery failed. The one-shot command does not queue retries.")
        }
        Outcome::Retry(None) => {
            Err("Delivery could not be confirmed. Check DNS, outbound TCP port 25, and the recipient server's STARTTLS. The one-shot command does not queue retries.")
        }
    }
}

fn identity() -> Result<(String, String), &'static str> {
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|_| "Check the system clock.")?
        .as_secs();
    let seconds = i64::try_from(seconds).map_err(|_| "Check the system clock.")?;
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|_| "Message ID randomness unavailable.")?;
    let id = format!("{:032x}", u128::from_be_bytes(random));
    Ok((
        mail_parser::DateTime::from_timestamp(seconds).to_rfc822(),
        id,
    ))
}
