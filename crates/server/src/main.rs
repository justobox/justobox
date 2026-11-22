#![forbid(unsafe_code)]

use julim_server::{database, smtp, workers};
use std::env;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

type Error = Box<dyn std::error::Error + Send + Sync>;

fn migrate() -> Result<(), Error> {
    let mut db = database::connect("julim_migrator", "julim-migrate")?;
    let mut transaction = db.transaction()?;
    transaction.batch_execute(include_str!("../../../migrations/001_foundation.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/002_mailbox.sql"))?;
    transaction.commit()?;
    Ok(())
}

fn ready() -> bool {
    let Ok(mut db) = database::connect("julim_runtime", "julim-http") else {
        return false;
    };
    let Ok(row) = db.query_one(
        "SELECT version, current_user::text FROM julim.schema_version WHERE version = 2",
        &[],
    ) else {
        return false;
    };
    row.get::<_, i32>(0) == 2 && row.get::<_, String>(1) == "julim_runtime"
}

fn request_line(stream: &mut TcpStream) -> Result<String, Error> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut headers = Vec::new();
    let mut first_line_end = None;
    while headers.len() < 8192 {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or("request timeout")?;
        stream.set_read_timeout(Some(remaining))?;
        let mut byte = [0];
        if stream.read(&mut byte)? == 0 {
            return Err("incomplete request".into());
        }
        headers.push(byte[0]);
        if first_line_end.is_none() {
            if headers.len() > 1024 {
                return Err("request line too large".into());
            }
            if headers.ends_with(b"\r\n") {
                first_line_end = Some(headers.len() - 2);
            }
        }
        if headers.ends_with(b"\r\n\r\n") {
            let end = first_line_end.ok_or("missing request line")?;
            return Ok(String::from_utf8(headers[..end].to_vec())?);
        }
    }
    Err("request too large".into())
}

fn handle(mut stream: TcpStream) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let line = request_line(&mut stream);
    let (status, body) = match line
        .as_deref()
        .map(str::split_whitespace)
        .map(Iterator::collect::<Vec<_>>)
    {
        Ok(parts) if parts.len() == 3 && matches!(parts[2], "HTTP/1.0" | "HTTP/1.1") => {
            match (parts[0], parts[1]) {
                ("GET", "/live") => ("200 OK", "alive\n"),
                ("GET", "/ready") if ready() => ("200 OK", "schema_version=2\n"),
                ("GET", "/ready") => ("503 Service Unavailable", "unavailable\n"),
                ("GET", _) => ("404 Not Found", "not found\n"),
                _ => ("405 Method Not Allowed", "method not allowed\n"),
            }
        }
        _ => ("400 Bad Request", "bad request\n"),
    };
    let response = format!("HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}", body.len());
    let _ = stream.write_all(response.as_bytes());
}

fn run() -> Result<(), Error> {
    match env::args().nth(1).as_deref() {
        Some("migrate") => return migrate(),
        Some("smtp") => return smtp::run(),
        Some("smtp-check") => return smtp::check(),
        Some("check") => {
            return if ready() {
                Ok(())
            } else {
                Err("unavailable".into())
            }
        }
        Some(_) => return Err("unknown command".into()),
        None => (),
    }
    // Fail fast for missing credentials, while allowing the database to be offline.
    let password = std::fs::read(env::var("JULIM_DB_PASSWORD_FILE")?)?;
    if password.is_empty() || password.len() > 1024 {
        return Err("invalid secret length".into());
    }
    let listener =
        TcpListener::bind(env::var("JULIM_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into()))?;
    workers::serve(listener, handle)?;
    Ok(())
}

fn main() {
    if run().is_err() {
        // Connection errors can contain credentials or infrastructure details.
        eprintln!("julim: operation failed; check configuration and database availability");
        std::process::exit(1);
    }
}
