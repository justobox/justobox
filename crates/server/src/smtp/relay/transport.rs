use super::config::RelayTransport;
use crate::{mailbox::Error, smtp::wire::DeadlineSocket};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) enum Outcome {
    Delivered,
    NoMailExchange,
    Retry(Option<i32>),
    Failed(i32),
}
impl Outcome {
    pub fn stored(self) -> (&'static str, Option<i32>) {
        match self {
            Self::Delivered => ("delivered", Some(250)),
            Self::NoMailExchange => ("failed", Some(556)),
            Self::Retry(code) => ("pending", code),
            Self::Failed(code) => ("failed", Some(code)),
        }
    }
}
type Connection = BufReader<rustls::StreamOwned<rustls::ClientConnection, DeadlineSocket>>;

pub(super) fn deliver(
    config: &RelayTransport,
    addresses: &[SocketAddr],
    sender: &str,
    recipient: &str,
    bytes: &[u8],
) -> Outcome {
    exchange(config, addresses, sender, recipient, bytes).unwrap_or(Outcome::Retry(None))
}

fn connect(config: &RelayTransport, addresses: &[SocketAddr]) -> Result<Connection, Error> {
    let deadline = Instant::now() + Duration::from_secs(30);
    for address in addresses {
        let timeout = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(3));
        if let Ok(socket) = TcpStream::connect_timeout(address, timeout) {
            let conn = rustls::ClientConnection::new(Arc::clone(&config.tls), config.name.clone())?;
            return Ok(BufReader::new(rustls::StreamOwned::new(
                conn,
                DeadlineSocket { socket, deadline },
            )));
        }
    }
    Err("relay unreachable".into())
}

fn exchange(
    config: &RelayTransport,
    addresses: &[SocketAddr],
    sender: &str,
    recipient: &str,
    bytes: &[u8],
) -> Result<Outcome, Error> {
    let mut wire = connect(config, addresses)?;
    expect(reply(&mut wire)?.0, 220)?;
    let domain = sender.split_once('@').expect("validated sender").1;
    let (code, ehlo) = command(&mut wire, &format!("EHLO {domain}\r\n"))?;
    expect(code, 250)?;
    if !authenticate(&mut wire, config, &ehlo)? {
        return Ok(Outcome::Retry(None));
    }
    send_envelope(&mut wire, sender, recipient, bytes)
}

fn send_envelope(
    wire: &mut Connection,
    sender: &str,
    recipient: &str,
    bytes: &[u8],
) -> Result<Outcome, Error> {
    for (text, accepted) in [
        (format!("MAIL FROM:<{sender}>\r\n"), &[250][..]),
        (format!("RCPT TO:<{recipient}>\r\n"), &[250, 251, 252][..]),
        ("DATA\r\n".into(), &[354][..]),
    ] {
        let code = command(wire, &text)?.0;
        if !accepted.contains(&code) {
            return Ok(rejected(code));
        }
    }
    send_data(wire, bytes)
}

fn authenticate(wire: &mut Connection, config: &RelayTransport, ehlo: &str) -> Result<bool, Error> {
    if let Some(auth) = &config.auth {
        if !ehlo.lines().any(|l| {
            l.get(4..).is_some_and(|s| {
                let value = s.to_ascii_uppercase();
                let mut words = value.split_whitespace();
                words.next() == Some("AUTH") && words.any(|word| word == "PLAIN")
            })
        }) {
            return Ok(false);
        }
        let code = command(wire, &format!("AUTH PLAIN {auth}\r\n"))?.0;
        if code != 235 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn send_data(wire: &mut Connection, bytes: &[u8]) -> Result<Outcome, Error> {
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b".") {
            wire.get_mut().write_all(b".")?;
        }
        wire.get_mut().write_all(line)?;
    }
    wire.get_mut().write_all(b".\r\n")?;
    let code = reply(wire)?.0;
    // Acceptance is durable even if QUIT would fail. Close without another read.
    Ok(if code == 250 {
        Outcome::Delivered
    } else {
        rejected(code)
    })
}

fn rejected(code: i32) -> Outcome {
    if (500..600).contains(&code) {
        Outcome::Failed(code)
    } else {
        Outcome::Retry(Some(code))
    }
}
fn expect(code: i32, wanted: i32) -> Result<(), Error> {
    if code == wanted {
        Ok(())
    } else {
        Err("unexpected relay response".into())
    }
}
fn command(wire: &mut BufReader<impl Read + Write>, text: &str) -> Result<(i32, String), Error> {
    wire.get_mut().write_all(text.as_bytes())?;
    reply(wire)
}

fn reply(wire: &mut impl BufRead) -> Result<(i32, String), Error> {
    let mut text = String::new();
    let mut code = None;
    for _ in 0..100 {
        let mut line = Vec::new();
        wire.take(513).read_until(b'\n', &mut line)?;
        if line.len() > 512
            || !line.ends_with(b"\r\n")
            || line.len() < 6
            || !line[..3].iter().all(u8::is_ascii_digit)
            || !matches!(line[3], b' ' | b'-')
        {
            return Err("invalid relay response".into());
        }
        let value = std::str::from_utf8(&line[..3])?.parse::<i32>()?;
        if !(200..600).contains(&value) || code.is_some_and(|old| old != value) {
            return Err("inconsistent relay response".into());
        }
        code = Some(value);
        text.push_str(std::str::from_utf8(&line)?);
        if line[3] == b' ' {
            return Ok((value, text));
        }
    }
    Err("relay response limit".into())
}

#[cfg(test)]
pub(super) mod direct_tests;

pub(super) fn direct(
    tls: &Arc<rustls::ClientConfig>,
    name: rustls::pki_types::ServerName<'static>,
    address: SocketAddr,
    ehlo: &str,
    sender: &str,
    recipient: &str,
    bytes: &[u8],
) -> Outcome {
    let result = (|| {
        let socket = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
        let mut plain = BufReader::new(DeadlineSocket {
            socket,
            deadline: Instant::now() + Duration::from_secs(20),
        });
        expect(reply(&mut plain)?.0, 220)?;
        let hello = format!("EHLO {ehlo}\r\n");
        let (code, extensions) = command(&mut plain, &hello)?;
        expect(code, 250)?;
        if !extensions.lines().skip(1).any(|line| {
            line.get(4..)
                .is_some_and(|s| s.eq_ignore_ascii_case("STARTTLS"))
        }) {
            return Err("mail server requires verified STARTTLS".into());
        }
        expect(command(&mut plain, "STARTTLS\r\n")?.0, 220)?;
        if !plain.buffer().is_empty() {
            return Err("early bytes before TLS handshake".into());
        }
        let conn = rustls::ClientConnection::new(Arc::clone(tls), name)?;
        let mut wire = BufReader::new(rustls::StreamOwned::new(conn, plain.into_inner()));
        expect(command(&mut wire, &hello)?.0, 250)?;
        send_envelope(&mut wire, sender, recipient, bytes)
    })();
    result.unwrap_or(Outcome::Retry(None))
}
