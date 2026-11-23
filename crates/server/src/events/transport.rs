use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

/// A protocol read must return even if an unfinished message keeps arriving.
pub(super) struct Transport {
    stream: TcpStream,
    deadline: Instant,
    reads: usize,
}

impl Transport {
    pub(super) fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            deadline: Instant::now(),
            reads: 0,
        }
    }

    pub(super) fn begin_read(&mut self) {
        self.deadline = Instant::now() + Duration::from_millis(100);
        self.reads = 64;
    }
}

impl Read for Transport {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let timeout = || io::Error::from(io::ErrorKind::TimedOut);
        let remaining = self
            .deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(timeout)?;
        if self.reads == 0 {
            return Err(timeout());
        }
        self.reads -= 1;
        self.stream.set_read_timeout(Some(remaining))?;
        let count = buffer.len().min(4096);
        self.stream.read(&mut buffer[..count])
    }
}

impl Write for Transport {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
