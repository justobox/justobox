use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub struct Wire {
    reader: BufReader<Transport>,
    expires: Instant,
}

enum Transport {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ServerConnection, DeadlineSocket>>),
}
impl Transport {
    fn set_deadline(&mut self, deadline: Instant) -> io::Result<()> {
        match self {
            Self::Plain(socket) => socket.set_read_timeout(Some(remaining(deadline)?)),
            Self::Tls(stream) => {
                stream.sock.deadline = deadline;
                Ok(())
            }
        }
    }
}

pub(super) struct DeadlineSocket {
    pub(super) socket: TcpStream,
    pub(super) deadline: Instant,
}
fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}
impl std::io::Read for DeadlineSocket {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.socket
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        std::io::Read::read(&mut self.socket, bytes)
    }
}
impl Write for DeadlineSocket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.socket
            .set_write_timeout(Some(remaining(self.deadline)?.min(Duration::from_secs(2))))?;
        self.socket.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}
impl std::io::Read for Transport {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(bytes),
            Self::Tls(stream) => stream.read(bytes),
        }
    }
}
impl Write for Transport {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(bytes),
            Self::Tls(stream) => stream.write(bytes),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Tls(stream) => stream.flush(),
        }
    }
}

impl Wire {
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        Ok(Self {
            reader: BufReader::new(Transport::Plain(stream)),
            expires: Instant::now() + Duration::from_secs(60),
        })
    }

    pub fn tls(
        stream: TcpStream,
        config: std::sync::Arc<rustls::ServerConfig>,
    ) -> io::Result<Self> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut tls = rustls::StreamOwned::new(
            rustls::ServerConnection::new(config).map_err(io::Error::other)?,
            DeadlineSocket {
                socket: stream,
                deadline: Instant::now() + Duration::from_secs(5),
            },
        );
        while tls.conn.is_handshaking() {
            tls.conn.complete_io(&mut tls.sock)?;
        }
        Ok(Self {
            reader: BufReader::new(Transport::Tls(Box::new(tls))),
            expires: Instant::now() + Duration::from_secs(60),
        })
    }

    pub fn reply(&mut self, reply: &str) -> io::Result<()> {
        self.reader
            .get_mut()
            .set_deadline(self.expires.min(Instant::now() + Duration::from_secs(2)))?;
        self.reader.get_mut().write_all(reply.as_bytes())
    }

    pub fn deadline(&self, seconds: u64) -> Instant {
        self.expires
            .min(Instant::now() + Duration::from_secs(seconds))
    }

    pub fn line(&mut self, limit: usize, deadline: Instant) -> io::Result<Vec<u8>> {
        let mut line = Vec::new();
        loop {
            self.reader.get_mut().set_deadline(deadline)?;
            let buffer = self.reader.fill_buf()?;
            if buffer.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let count = buffer
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(buffer.len(), |end| end + 1);
            if line.len() + count > limit {
                return Err(io::ErrorKind::InvalidData.into());
            }
            line.extend_from_slice(&buffer[..count]);
            self.reader.consume(count);
            if line.ends_with(b"\n") {
                break;
            }
        }
        if !line.ends_with(b"\r\n") || line[..line.len() - 2].contains(&b'\r') {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(line)
    }
}
