use super::{command, wire::Wire, Session};
use crate::{configuration, database, mailbox::Error, workers};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::net::TcpListener;

pub fn run() -> Result<(), Error> {
    let certificates = super::certificates::Source::load()?;
    let listener = TcpListener::bind(configuration::submission_bind()?)?;
    workers::serve(listener, move |stream| {
        let Some(config) = certificates.snapshot() else {
            return;
        };
        if let Ok(wire) = Wire::tls(stream, config) {
            let _ = Session {
                wire,
                greeted: false,
                helo: String::new(),
                reverse_path: String::new(),
                peer_ip: None,
                scanner: None,
                sender: false,
                recipients: Vec::new(),
                submission: true,
                credential: None,
                auth_attempts: 0,
            }
            .run();
        }
    })?;
    Ok(())
}

fn credentials(argument: &str) -> Option<(String, String)> {
    let (mechanism, encoded) = argument.split_once(' ')?;
    if !mechanism.eq_ignore_ascii_case("PLAIN") {
        return None;
    }
    let decoded = STANDARD.decode(encoded).ok()?;
    let value = std::str::from_utf8(&decoded).ok()?;
    let fields: Vec<_> = value.split('\0').collect();
    if fields.len() != 3 || (!fields[0].is_empty() && fields[0] != fields[1]) {
        return None;
    }
    let address = command::address(fields[1])?;
    let token = fields[2];
    if token.len() != 64
        || !token
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    Some((address, token.to_owned()))
}

impl Session {
    pub(super) fn authenticate(&mut self, argument: &str) -> &'static str {
        if !self.greeted || self.sender || self.credential.is_some() {
            return "503 Invalid authentication sequence\r\n";
        }
        if self.auth_attempts >= 3 {
            return "454 Authentication attempt limit\r\n";
        }
        self.auth_attempts += 1;
        let Some((address, token)) = credentials(argument) else {
            return "501 Invalid AUTH PLAIN credentials\r\n";
        };
        match authorized(&address, &token) {
            Ok(true) => {
                self.credential = Some((address, token));
                "235 Authenticated\r\n"
            }
            Ok(false) => "535 Invalid credentials\r\n",
            Err(_) => "454 Authentication unavailable\r\n",
        }
    }
}

pub(super) fn authorized(address: &str, token: &str) -> Result<bool, Error> {
    let mut db = database::connect(
        database::Role::Runtime,
        database::Application::SubmissionAuth,
    )?;
    Ok(db
        .query_opt(
            "SELECT * FROM justobox.submission_identity($1,$2)",
            &[&token, &address],
        )?
        .is_some())
}
