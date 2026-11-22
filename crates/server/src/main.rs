#![forbid(unsafe_code)]

use postgres::{Client, Config, NoTls};
use std::env;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

type Error = Box<dyn std::error::Error + Send + Sync>;

fn database(role: &str) -> Result<Client, Error> {
    let password = std::fs::read(env::var("JULIM_DB_PASSWORD_FILE")?)?;
    if password.is_empty() || password.len() > 1024 {
        return Err("invalid secret length".into());
    }
    let mut config = Config::new();
    config
        .host(&env::var("JULIM_DB_HOST").unwrap_or_else(|_| "db".into()))
        .port(
            env::var("JULIM_DB_PORT")
                .unwrap_or_else(|_| "5432".into())
                .parse()?,
        )
        .dbname("julim")
        .user(role)
        .password(password)
        .connect_timeout(Duration::from_secs(2))
        .options("-c statement_timeout=2000 -c lock_timeout=2000 -c search_path=pg_catalog");
    Ok(config.connect(NoTls)?)
}

fn migrate() -> Result<(), Error> {
    let mut db = database("julim_migrator")?;
    let mut transaction = db.transaction()?;
    transaction.batch_execute(include_str!("../../../migrations/001_foundation.sql"))?;
    transaction.commit()?;
    Ok(())
}

fn ready() -> bool {
    let Ok(mut db) = database("julim_runtime") else {
        return false;
    };
    let Ok(row) = db.query_one(
        "SELECT version, current_user::text FROM julim.schema_version WHERE version = 1",
        &[],
    ) else {
        return false;
    };
    row.get::<_, i32>(0) == 1 && row.get::<_, String>(1) == "julim_runtime"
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
                ("GET", "/ready") if ready() => ("200 OK", "schema_version=1\n"),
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
    let (sender, receiver) = mpsc::sync_channel::<TcpStream>(16);
    let receiver = Arc::new(Mutex::new(receiver));
    for _ in 0..4 {
        let receiver = Arc::clone(&receiver);
        std::thread::spawn(move || loop {
            let stream = receiver.lock().expect("worker queue poisoned").recv();
            match stream {
                Ok(stream) => handle(stream),
                Err(_) => break,
            }
        });
    }
    for stream in listener.incoming() {
        // A fixed worker count and bounded queue cap memory, connections, and threads.
        let _ = sender.try_send(stream?);
    }
    Ok(())
}

fn main() {
    if run().is_err() {
        // Connection errors can contain credentials or infrastructure details.
        eprintln!("julim: operation failed; check configuration and database availability");
        std::process::exit(1);
    }
}
