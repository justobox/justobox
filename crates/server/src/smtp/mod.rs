mod command;
pub mod mx;
pub mod relay;
pub(crate) mod spam;
mod submission;
mod wire;
pub use command::address as normalize_address;
pub use submission::run as run_submission;

use crate::{
    database,
    mailbox::{Error, Store, MAX_DELIVERY_BYTES, MAX_MESSAGE_BYTES, MAX_RECIPIENTS},
    workers,
};
use std::io;
use std::net::{TcpListener, TcpStream};
use std::time::Duration;
use wire::Wire;

struct Session {
    wire: Wire,
    greeted: bool,
    helo: String,
    reverse_path: String,
    peer_ip: Option<std::net::IpAddr>,
    scanner: Option<spam::Scanner>,
    sender: bool,
    recipients: Vec<String>,
    submission: bool,
    credential: Option<(String, String)>,
    auth_attempts: u8,
}

fn store() -> Result<Store, Error> {
    let mut client = database::connect(database::Role::Runtime, database::Application::Smtp)?;
    client.batch_execute("SET transaction_timeout = '10s'")?;
    Ok(Store::new(client))
}

fn data_read_error(error: io::Error) -> &'static str {
    if error.kind() == io::ErrorKind::InvalidData {
        "552 Invalid or oversized DATA line\r\n"
    } else {
        "421 DATA interrupted; retry later\r\n"
    }
}

impl Session {
    fn reset(&mut self) {
        self.sender = false;
        self.reverse_path.clear();
        self.recipients.clear();
    }

    fn mail(&mut self, argument: &str) -> &'static str {
        self.reset();
        if self.submission {
            let Some((address, token)) = &self.credential else {
                return "530 Authentication required\r\n";
            };
            match submission::authorized(address, token) {
                Ok(true) => (),
                Ok(false) => return "530 Authentication required\r\n",
                Err(_) => return "454 Authentication unavailable; retry later\r\n",
            }
            if command::path(argument, "FROM:")
                .and_then(|(sender, _)| command::address(sender))
                .as_ref()
                != Some(address)
            {
                return "553 Sender must match authenticated account\r\n";
            }
        }
        if !self.greeted {
            return "503 Send HELO first\r\n";
        }
        match command::mail(argument) {
            Ok(()) => {
                self.sender = true;
                self.reverse_path = command::path(argument, "FROM:")
                    .expect("validated sender")
                    .0
                    .to_owned();
                "250 Sender accepted\r\n"
            }
            Err(reply) => reply,
        }
    }

    fn recipient(&mut self, argument: &str) -> &'static str {
        if !self.sender {
            return "503 Send MAIL first\r\n";
        }
        if self.recipients.len() >= MAX_RECIPIENTS {
            return "452 Too many recipients\r\n";
        }
        let Some((address, "")) = command::path(argument, "TO:") else {
            return "501 Invalid recipient path\r\n";
        };
        let Some(address) = command::address(address) else {
            return "501 Invalid recipient\r\n";
        };
        if self.submission {
            self.recipients.push(address);
            return "250 Recipient accepted for submission\r\n";
        }
        match store().and_then(|mut store| store.recipient_exists(&address)) {
            Ok(true) => {
                self.recipients.push(address);
                "250 Recipient accepted\r\n"
            }
            Ok(false) => "550 Recipient unavailable\r\n",
            Err(_) => "451 Storage unavailable\r\n",
        }
    }

    fn data(&mut self) -> io::Result<bool> {
        if self.recipients.is_empty() {
            self.wire.reply("503 Send RCPT first\r\n")?;
            return Ok(true);
        }
        self.wire.reply("354 End with <CRLF>.<CRLF>\r\n")?;
        let reply = match self.message() {
            Ok(message) => {
                let result = if self.submission {
                    crate::mail_submission::accept_smtp(
                        self.credential.as_ref().expect("authenticated envelope"),
                        &self.recipients,
                        &message,
                    )
                } else {
                    self.accept_inbound(message)
                };
                match result {
                    Ok(_) => "250 Message committed\r\n",
                    Err(_) => "451 Delivery not confirmed; retry later\r\n",
                }
            }
            Err(reply) => {
                self.wire.reply(reply)?;
                return Ok(false);
            }
        };
        self.reset();
        self.wire.reply(reply)?;
        Ok(true)
    }

    fn accept_inbound(&self, message: Vec<u8>) -> Result<(), Error> {
        let message = bytes::Bytes::from(message);
        let scan = self.scanner.as_ref().map(|scanner| {
            scanner.scan(
                message.clone(),
                spam::Envelope {
                    ip: self.peer_ip,
                    helo: &self.helo,
                    sender: &self.reverse_path,
                    recipients: &self.recipients,
                },
            )
        });
        store()?.accept_scanned(&self.recipients, &message, scan.as_ref())?;
        Ok(())
    }

    fn message(&mut self) -> Result<Vec<u8>, &'static str> {
        let deadline = self.wire.deadline(15);
        let copies = self
            .recipients
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let limit = MAX_MESSAGE_BYTES.min(MAX_DELIVERY_BYTES / copies);
        let mut message = Vec::new();
        loop {
            let line = self.wire.line(1001, deadline).map_err(data_read_error)?;
            if line == b".\r\n" {
                break;
            }
            let unstuffed = line.strip_prefix(b".").unwrap_or(&line);
            if unstuffed.len() > 1000 || message.len() + unstuffed.len() > limit {
                return Err("552 Message too large\r\n");
            }
            if unstuffed.iter().any(|byte| *byte == 0 || !byte.is_ascii()) {
                return Err("554 Only 7-bit message data is supported\r\n");
            }
            message.extend_from_slice(unstuffed);
        }
        if message.is_empty() {
            return Err("554 Empty message\r\n");
        }
        Ok(message)
    }

    fn command(&mut self, line: &str) -> io::Result<bool> {
        let (verb, argument) = line.split_once(' ').unwrap_or((line, ""));
        let verb = verb.to_ascii_uppercase();
        let reply = match verb.as_str() {
            "EHLO" | "HELO" if !argument.is_empty() => {
                self.reset();
                self.greeted = true;
                self.helo = argument.to_owned();
                if verb == "EHLO" {
                    if self.submission {
                        "250-justobox.local\r\n250-AUTH PLAIN\r\n250 SIZE 35000000\r\n"
                    } else {
                        "250-justobox.local\r\n250 SIZE 35000000\r\n"
                    }
                } else {
                    "250 justobox.local\r\n"
                }
            }
            "MAIL" => self.mail(argument),
            "AUTH" if self.submission => self.authenticate(argument),
            "RCPT" => self.recipient(argument),
            "DATA" if argument.is_empty() => return self.data(),
            "RSET" if argument.is_empty() => {
                self.reset();
                "250 Reset\r\n"
            }
            "NOOP" => "250 OK\r\n",
            "QUIT" if argument.is_empty() => {
                self.wire.reply("221 Closing\r\n")?;
                return Ok(false);
            }
            "EHLO" | "HELO" | "DATA" | "RSET" | "QUIT" => "501 Invalid arguments\r\n",
            _ => "502 Command not supported\r\n",
        };
        self.wire.reply(reply)?;
        Ok(true)
    }

    fn run(&mut self) -> io::Result<()> {
        self.wire.reply("220 justobox.local ESMTP\r\n")?;
        for _ in 0..200 {
            let line = match self.wire.line(512, self.wire.deadline(5)) {
                Ok(line) if line.is_ascii() && !line.contains(&0) => line,
                Err(error) if error.kind() != io::ErrorKind::InvalidData => {
                    self.wire.reply("421 Session ended\r\n")?;
                    return Ok(());
                }
                _ => {
                    self.wire.reply("500 Invalid command line\r\n")?;
                    return Ok(());
                }
            };
            let line = std::str::from_utf8(&line[..line.len() - 2]).expect("ASCII command");
            if !self.command(line)? {
                return Ok(());
            }
        }
        self.wire.reply("421 Command limit exceeded\r\n")
    }
}

fn handle(stream: TcpStream, scanner: Option<spam::Scanner>) {
    let peer_ip = stream.peer_addr().ok().map(|peer| peer.ip());
    if let Ok(wire) = Wire::new(stream) {
        let _ = Session {
            wire,
            greeted: false,
            helo: String::new(),
            reverse_path: String::new(),
            peer_ip,
            scanner,
            sender: false,
            recipients: Vec::new(),
            submission: false,
            credential: None,
            auth_attempts: 0,
        }
        .run();
    }
}

pub fn run() -> Result<(), Error> {
    use crate::configuration;
    configuration::Database::load()?.password()?;
    let listener = TcpListener::bind(configuration::smtp_bind()?)?;
    let scanner = configuration::rspamd_origin()?
        .map(|origin| spam::Scanner::new(&origin).ok_or("invalid JUSTOBOX_RSPAMD_ORIGIN"))
        .transpose()?;
    workers::serve(listener, move |stream| handle(stream, scanner.clone()))?;
    Ok(())
}

pub fn check() -> Result<(), Error> {
    let stream = TcpStream::connect_timeout(&"127.0.0.1:2525".parse()?, Duration::from_secs(2))?;
    let mut wire = Wire::new(stream)?;
    if !wire.line(512, wire.deadline(2))?.starts_with(b"220 ") {
        return Err("SMTP unavailable".into());
    }
    database::connect(database::Role::Runtime, database::Application::SmtpCheck)?;
    Ok(())
}

pub mod certificates;
