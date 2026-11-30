//! Fixed socket and verification pools. Stalled database work cannot hold a socket open.
mod transport;
use crate::http::{Request, Response};
use crate::web_connection::Connection;
use base64::{engine::general_purpose::STANDARD, Engine};
use justobox_server::{auth::Identity, browser_auth};
use std::{
    io::Write,
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use transport::Transport;
use tungstenite::{
    handshake::server,
    protocol::{Role, WebSocketConfig},
    Message, WebSocket,
};

type Scope = (i64, i64);
struct State {
    identity: Identity,
    count: String,
}
struct Check {
    token: String,
    reply: mpsc::SyncSender<Option<State>>,
}
struct Socket {
    stream: Connection,
    token: String,
    scope: Scope,
    response: server::Response,
}
struct Pool {
    sockets: mpsc::SyncSender<Socket>,
    checks: mpsc::SyncSender<Check>,
    scopes: Mutex<Vec<Scope>>,
}
static POOL: OnceLock<Pool> = OnceLock::new();

fn workers<T: Send + 'static>(count: usize, handler: fn(T)) -> mpsc::SyncSender<T> {
    let (sender, receiver) = mpsc::sync_channel(count);
    let receiver = Arc::new(Mutex::new(receiver));
    for _ in 0..count {
        let receiver = Arc::clone(&receiver);
        std::thread::spawn(move || loop {
            let Ok(job) = receiver.lock().expect("event queue available").recv() else {
                break;
            };
            handler(job);
        });
    }
    sender
}

pub(crate) fn initialize() {
    POOL.get_or_init(|| Pool {
        sockets: workers(8, serve),
        checks: workers(4, verify),
        scopes: Mutex::new(Vec::new()),
    });
}

fn verify(check: Check) {
    let result = browser_auth::authenticate(&check.token)
        .ok()
        .flatten()
        .and_then(|identity| {
            crate::jmap::state(&identity)
                .ok()
                .map(|count| State { identity, count })
        });
    let _ = check.reply.try_send(result);
}

fn check(token: &str) -> Option<State> {
    let (sender, receiver) = mpsc::sync_channel(1);
    POOL.get()?
        .checks
        .try_send(Check {
            token: token.into(),
            reply: sender,
        })
        .ok()?;
    receiver.recv_timeout(Duration::from_secs(4)).ok().flatten()
}

fn handshake(request: &Request) -> Option<server::Response> {
    if request.version != "HTTP/1.1" || request.method != "GET" || request.length != 0 {
        return None;
    }
    let key = request.fields.get("sec-websocket-key")?;
    if STANDARD.decode(key).ok()?.len() != 16 {
        return None;
    }
    let mut upgrade = server::Request::builder().method("GET").uri("/events");
    for (name, value) in &request.fields {
        upgrade = upgrade.header(name, value);
    }
    server::create_response(&upgrade.body(()).ok()?).ok()
}

pub(crate) fn upgrade(
    mut stream: Connection,
    request: &Request,
    origin: &justobox_server::configuration::Origin,
) {
    let response = match prepare(request, origin) {
        Ok((token, scope, response)) => {
            let pool = POOL.get().expect("event pool initialized");
            let mut scopes = pool.scopes.lock().expect("socket scopes available");
            if scopes.len() >= 8 || scopes.iter().filter(|s| **s == scope).count() >= 2 {
                unavailable().write(&mut stream);
                return;
            }
            scopes.push(scope);
            drop(scopes);
            // At most eight reservations exist, so the eight-worker/eight-slot pool has space.
            let job = Socket {
                stream,
                token,
                scope,
                response,
            };
            if let Err(
                mpsc::TrySendError::Full(mut job) | mpsc::TrySendError::Disconnected(mut job),
            ) = pool.sockets.try_send(job)
            {
                release(scope);
                unavailable().write(&mut job.stream);
            }
            return;
        }
        Err(response) => response,
    };
    response.write(&mut stream);
}

fn unavailable() -> Response {
    Response::text("503 Service Unavailable", "unavailable\n")
}

fn prepare(
    request: &Request,
    origin: &justobox_server::configuration::Origin,
) -> Result<(String, Scope, server::Response), Response> {
    let Some(token) = &request.session else {
        return Err(Response::text("401 Unauthorized", "unauthorized\n"));
    };
    if !crate::browser::same_origin(request, origin) {
        return Err(crate::browser::forbidden(origin));
    }
    let response =
        handshake(request).ok_or_else(|| Response::text("400 Bad Request", "bad request\n"))?;
    let state = check(token).ok_or_else(unavailable)?;
    Ok((
        token.clone(),
        (state.identity.tenant, state.identity.account),
        response,
    ))
}

fn release(scope: Scope) {
    let pool = POOL.get().expect("event pool initialized");
    let mut scopes = pool.scopes.lock().expect("socket scopes available");
    if let Some(index) = scopes.iter().position(|s| *s == scope) {
        scopes.swap_remove(index);
    }
}

fn serve(mut job: Socket) {
    job.stream
        .set_write_deadline(Instant::now() + transport::WRITE_TIMEOUT);
    if server::write_response(&mut job.stream, &job.response).is_ok() && job.stream.flush().is_ok()
    {
        let config = WebSocketConfig::default()
            .read_buffer_size(4096)
            .write_buffer_size(0)
            .max_write_buffer_size(4096)
            .max_message_size(Some(1024))
            .max_frame_size(Some(1024));
        let mut socket =
            WebSocket::from_raw_socket(Transport::new(job.stream), Role::Server, Some(config));
        connected(&mut socket, &job.token, job.scope);
    }
    release(job.scope);
}

fn connected(socket: &mut WebSocket<Transport>, token: &str, scope: Scope) {
    let mut last_count = None;
    loop {
        let Some(state) = check(token) else {
            return;
        };
        if (state.identity.tenant, state.identity.account) != scope {
            return;
        }
        if last_count.as_ref() != Some(&state.count) {
            if socket.send(Message::text("resync")).is_err() {
                return;
            }
            last_count = Some(state.count);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            socket.get_mut().begin_read();
            match socket.read() {
                Ok(Message::Ping(_) | Message::Pong(_)) => {
                    if socket.flush().is_err() {
                        return;
                    }
                }
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                    ) => {}
                _ => return,
            }
        }
    }
}
