use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) enum Connection {
    Plain(BoundedSocket),
    Tls(Box<rustls::StreamOwned<rustls::ServerConnection, BoundedSocket>>),
}

impl Connection {
    pub(crate) fn plain(socket: TcpStream) -> Self {
        Self::Plain(BoundedSocket::new(socket))
    }

    pub(crate) fn tls(socket: TcpStream, config: Arc<rustls::ServerConfig>) -> io::Result<Self> {
        let mut tls = rustls::StreamOwned::new(
            rustls::ServerConnection::new(config).map_err(io::Error::other)?,
            BoundedSocket::new(socket),
        );
        while tls.conn.is_handshaking() {
            tls.conn.complete_io(&mut tls.sock)?;
        }
        Ok(Self::Tls(Box::new(tls)))
    }

    pub(crate) fn peer_addr(&self) -> io::Result<SocketAddr> {
        match self {
            Self::Plain(socket) => socket.socket.peer_addr(),
            Self::Tls(tls) => tls.sock.socket.peer_addr(),
        }
    }

    fn socket(&mut self) -> &mut BoundedSocket {
        match self {
            Self::Plain(socket) => socket,
            Self::Tls(tls) => &mut tls.sock,
        }
    }

    pub(crate) fn set_read_deadline(&mut self, deadline: Instant) {
        self.socket().read_deadline = deadline;
    }

    pub(crate) fn set_write_deadline(&mut self, deadline: Instant) {
        self.socket().write_deadline = deadline;
    }
}

impl Read for Connection {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(socket) => socket.read(bytes),
            Self::Tls(tls) => tls.read(bytes),
        }
    }
}

impl Write for Connection {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(socket) => socket.write(bytes),
            Self::Tls(tls) => tls.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(socket) => socket.flush(),
            Self::Tls(tls) => tls.flush(),
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Self::Tls(tls) = self {
            tls.conn.send_close_notify();
            let _ = tls.flush();
        }
    }
}

pub(crate) struct BoundedSocket {
    socket: TcpStream,
    read_deadline: Instant,
    write_deadline: Instant,
}

impl BoundedSocket {
    fn new(socket: TcpStream) -> Self {
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        Self {
            socket,
            read_deadline: deadline,
            write_deadline: deadline,
        }
    }
}

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}

impl Read for BoundedSocket {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.socket
            .set_read_timeout(Some(remaining(self.read_deadline)?))?;
        self.socket.read(bytes)
    }
}

impl Write for BoundedSocket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.socket
            .set_write_timeout(Some(remaining(self.write_deadline)?))?;
        self.socket.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}
