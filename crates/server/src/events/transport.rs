use crate::web_connection::Connection;
use std::{
    io::{self, Read, Write},
    time::{Duration, Instant},
};

pub(super) const WRITE_TIMEOUT: Duration = Duration::from_millis(500);

/// A protocol read must return even if an unfinished message keeps arriving.
pub(super) struct Transport {
    stream: Connection,
    deadline: Instant,
    reads: usize,
}

impl Transport {
    pub(super) fn new(stream: Connection) -> Self {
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
        if self.reads == 0 || Instant::now() >= self.deadline {
            return Err(timeout());
        }
        self.reads -= 1;
        self.stream.set_read_deadline(self.deadline);
        let count = buffer.len().min(4096);
        self.stream.read(&mut buffer[..count])
    }
}

impl Write for Transport {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream
            .set_write_deadline(Instant::now() + WRITE_TIMEOUT);
        self.stream.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream
            .set_write_deadline(Instant::now() + WRITE_TIMEOUT);
        self.stream.flush()
    }
}
